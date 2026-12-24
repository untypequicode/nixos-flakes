# Script du test d'intégration (préfixé par nix/vm-test.nix de HELPER, PACKAGE et SYSTEM).
import json
import re
import shlex

PROFILE = "/nix/var/nix/profiles/system"
MARKER = "/etc/nixos-flakes-marker"
POLICY = (
    "/run/current-system/sw/share/polkit-1/actions/"
    "io.github.untypequicode.nixos-flakes.policy"
)
ALICE_ENV = (
    "XDG_RUNTIME_DIR=/run/user/1000 "
    "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus"
)
CLI = PACKAGE + "/bin/nixos-flakes"
BASE_URL = "http://127.0.0.1:7319"


def alice(cmd: str) -> str:
    """Commande lancée en alice (hors session), avec l'accès à son gestionnaire systemd."""
    return f"runuser -u alice -- env {ALICE_ENV} sh -c {shlex.quote(cmd)}"


def in_user_service(argv: str) -> str:
    """`argv` lancé dans un service transitoire du gestionnaire systemd d'alice (sorties
    réunies, stdin nul) : même contexte que le démon et le minuteur (ni session logind, ni
    terminal, ni agent polkit)."""
    return alice(
        "systemd-run --user --wait --pipe --quiet --collect --service-type=exec -- "
        + argv
        + " 2>&1 </dev/null"
    )


def marker() -> str:
    return machine.succeed(f"cat {MARKER}").strip()


def current_gen() -> int:
    link = machine.succeed(f"readlink {PROFILE}").strip()
    m = re.fullmatch(r"system-(\d+)-link", link)
    assert m, f"profil système inattendu : {link}"
    return int(m.group(1))


def gen_numbers() -> list[int]:
    out = machine.succeed(f"ls -d {PROFILE}-*-link")
    return sorted(int(n) for n in re.findall(r"system-(\d+)-link", out))


def helper(args: str, expect: int = 0) -> str:
    # stdin nul : l'assistant lit stdin (ligne `cancel`) et ne doit pas consommer celui de la
    # console du pilote de test.
    status, out = machine.execute(f"timeout 300 {HELPER} {args} 2>&1 </dev/null")
    assert status == expect, f"assistant {args} : code {status}, attendu {expect}\n{out}"
    return out


def curl_code(args: str) -> str:
    return machine.succeed(f"curl -s -o /dev/null -w '%{{http_code}}' {args}").strip()


start_all()
machine.wait_for_unit("multi-user.target")
machine.wait_for_unit("user@1000.service")

BASE = machine.succeed("readlink -f /run/current-system").strip()
VARIANT = machine.succeed("readlink -f /run/current-system/specialisation/marker").strip()
assert marker() == "A"

with subtest("module : polkit, politique et défauts système"):
    machine.succeed("systemctl cat polkit.service")
    policy = machine.succeed(f"cat {POLICY}")
    assert (
        f'<annotate key="org.freedesktop.policykit.exec.path">{HELPER}</annotate>' in policy
    ), policy
    conf = machine.succeed("cat /etc/nixos-flakes/config.toml")
    assert 'system_repo = "/etc/nixos"' in conf, conf
    assert f'helper = "{HELPER}"' in conf, conf
    assert "dashboard_port = 7319" in conf, conf
    assert 'apply_mode = "switch"' in conf, conf
    rules = machine.succeed("cat /etc/polkit-1/rules.d/*.rules")
    assert f'"{HELPER} apply switch"' in rules, rules

with subtest("assistant : refus hors root et arguments invalides"):
    status, out = machine.execute(alice(f"{HELPER} apply switch 2>&1"))
    assert status == 1 and "root" in out, f"{status} {out}"
    for bad in ["switch-to 0", "apply foo", "", "rollback now", "clean keep 0", "'apply switch'"]:
        out = helper(bad, expect=2)
        assert "usage" in out, out

with subtest("préparation : générations et dépôt système"):
    # Génération du système démarré, puis de la spécialisation (marqueur B), sans activation.
    machine.succeed(f"nix-env -p {PROFILE} --set {BASE}")
    GEN_BASE = current_gen()
    machine.succeed(f"nix-env -p {PROFILE} --set {VARIANT}")
    GEN_VARIANT = current_gen()
    assert GEN_VARIANT == GEN_BASE + 1
    assert marker() == "A"

    # Dépôt système : /etc/nixos appartient à root ; l'ACL du module (tmpfiles, posée au
    # démarrage si le dossier existe) permet à alice d'y écrire.
    machine.succeed("mkdir -p /etc/nixos /srv/marker-src && echo 1 > /srv/marker-src/v")
    machine.succeed("systemd-tmpfiles --create")
    acl = machine.succeed("getfacl -p /etc/nixos")
    assert "user:alice:rwx" in acl and "mask::rwx" in acl, acl
    # Configuration `machine` (nom d'hôte) : enveloppe triviale de la spécialisation (des liens
    # vers ses fichiers), construite hors ligne. L'input `marker` permet à `nix flake update`
    # de changer le verrou (mise à niveau automatique).
    flake = (
        "{\n"
        '  inputs.marker = { url = "path:/srv/marker-src"; flake = false; };\n'
        "  outputs = { self, marker }: {\n"
        "    nixosConfigurations.machine.config.system.build.toplevel = derivation {\n"
        '      name = "nixos-system-machine-enveloppe";\n'
        f'      system = "{SYSTEM}";\n'
        '      builder = "/run/current-system/sw/bin/bash";\n'
        '      args = [ "-c" "PATH=/run/current-system/sw/bin; mkdir $out && '
        f'ln -s {VARIANT}/* $out/" ];\n'
        "    };\n"
        "  };\n"
        "}\n"
    )
    machine.succeed(alice(f"cat > /etc/nixos/flake.nix <<'EOF'\n{flake}EOF"))
    machine.succeed(alice("cd /etc/nixos && nix flake lock"))
    machine.succeed("test -f /etc/nixos/flake.lock")

with subtest("polkit : depuis un service utilisateur d'alice"):
    gen_before = current_gen()
    # Hors règle : pas d'agent d'authentification, pkexec échoue sans rien lancer.
    for verb in ["rollback", "apply test", "switch-to 1", "clean keep 1"]:
        status, out = machine.execute(in_user_service(f"/run/wrappers/bin/pkexec {HELPER} {verb}"))
        assert status in (126, 127), f"pkexec {verb} : code {status}\n{out}"
        assert "\x1edone" not in out, out
    assert current_gen() == gen_before and marker() == "A"

    # `command_line` identique (« <assistant> apply switch ») avec un seul argument : polkit
    # l'autorise, l'assistant refuse le découpage (code 2) et ne fait rien.
    status, out = machine.execute(in_user_service(f"/run/wrappers/bin/pkexec {HELPER} 'apply switch'"))
    assert status == 2 and "usage" in out, f"{status}\n{out}"
    assert current_gen() == gen_before

    # La règle : `apply switch` sans mot de passe, ni session ni terminal.
    out = machine.succeed(in_user_service(f"/run/wrappers/bin/pkexec {HELPER} apply switch"))
    assert "\x1edone ok" in out, out
    GEN_WRAPPED = current_gen()
    assert GEN_WRAPPED == GEN_VARIANT + 1, out
    WRAPPED = machine.succeed(f"readlink -f {PROFILE}").strip()
    assert WRAPPED.endswith("-nixos-system-machine-enveloppe"), WRAPPED
    assert marker() == "B"
    assert machine.succeed("readlink -f /run/current-system").strip() == VARIANT

with subtest("assistant : switch-to, rollback, clean"):
    helper(f"switch-to {GEN_BASE}")
    assert current_gen() == GEN_BASE and marker() == "A"
    helper(f"switch-to {GEN_VARIANT}")
    assert current_gen() == GEN_VARIANT and marker() == "B"
    helper("rollback")
    assert current_gen() == GEN_BASE and marker() == "A"
    helper("switch-to 999", expect=1)
    # Active : l'enveloppe ; démarrage : GEN_BASE. Toutes datées de 2000 : `older-than` ne
    # supprime que la spécialisation.
    helper(f"switch-to {GEN_WRAPPED}")
    assert marker() == "B"
    machine.succeed(f"touch -h -d 2000-01-01 {PROFILE}-*-link")
    out = helper("clean older-than 1")
    assert GEN_VARIANT not in gen_numbers(), out
    assert GEN_BASE in gen_numbers() and GEN_WRAPPED in gen_numbers(), out
    assert current_gen() == GEN_WRAPPED
    out = helper("clean keep 1")
    assert "Aucune génération à supprimer" in out, out
    machine.succeed(f"test -x {WRAPPED}/bin/switch-to-configuration")

with subtest("mise à niveau automatique : service utilisateur réel (minuteur)"):
    lock_before = machine.succeed("cat /etc/nixos/flake.lock")
    machine.succeed("echo 2 > /srv/marker-src/v")
    # Repart du système démarré : la mise à niveau doit réappliquer l'enveloppe (marqueur B).
    helper(f"switch-to {GEN_BASE}")
    assert marker() == "A"
    # `--no-block` : l'activation réexécute le gestionnaire systemd d'alice (« reloading user
    # units »), ce qui couperait la connexion d'un `systemctl start` bloquant ; le service, lui,
    # continue.
    unit = "nixos-flakes-upgrade.service"
    machine.succeed(alice(f"systemctl --user start --no-block {unit}"))
    machine.wait_until_succeeds(
        alice(f"systemctl --user show -p ActiveState --value {unit} | grep -qx inactive"),
        timeout=300,
    )
    result = machine.succeed(alice(f"systemctl --user show -p Result --value {unit}")).strip()
    assert result == "success", result
    record = json.loads(
        machine.succeed("cat /home/alice/.local/state/nixos-flakes/upgrade.json")
    )
    assert record["outcome"] == "applied", record
    assert machine.succeed("cat /etc/nixos/flake.lock") != lock_before
    assert marker() == "B"
    assert machine.succeed(f"readlink -f {PROFILE}").strip() == WRAPPED

with subtest("démon : service utilisateur et API HTTP"):
    machine.succeed(alice("systemctl --user start nixos-flakes-daemon.service"))
    info_file = "/run/user/1000/nixos-flakes/dashboard.json"
    machine.wait_until_succeeds(f"test -s {info_file}", timeout=60)
    assert machine.succeed(f"stat -c '%a %U' {info_file}").strip() == "600 alice"
    info = json.loads(machine.succeed(f"cat {info_file}"))
    assert info["url"] == BASE_URL, info
    token = info["token"]
    bearer = f"-H 'Authorization: Bearer {token}'"
    machine.wait_until_succeeds(f"curl -sf {bearer} {BASE_URL}/api/status", timeout=30)

    status = json.loads(machine.succeed(f"curl -sf {bearer} {BASE_URL}/api/status"))
    assert status["helper_target"]["repo"] == "/etc/nixos", status
    assert status["helper_target"]["attr"] == "machine", status
    assert status["auto_upgrade"]["installed"], status
    assert curl_code(f"{BASE_URL}/api/status") == "401"
    assert curl_code(f"{bearer} -H 'Host: evil.example:7319' {BASE_URL}/api/status") == "421"

    # Échange du jeton contre le cookie de session.
    headers = machine.succeed(
        f"curl -s -D - -o /dev/null -c /tmp/jar '{BASE_URL}/auth?token={token}&next=/jobs'"
    ).lower()
    assert headers.startswith("http/1.1 303"), headers
    assert "location: /jobs" in headers, headers
    assert re.search(r"set-cookie: nf_session=[^;]+;.*httponly", headers), headers
    assert "samesite=strict" in headers, headers
    assert curl_code(f"-b /tmp/jar {BASE_URL}/api/status") == "200"
    cookie = "-b /tmp/jar -H 'Content-Type: application/json' -d '{}'"
    # Requête modifiante avec le cookie : Origin obligatoire et exact.
    assert curl_code(f"-X POST {cookie} {BASE_URL}/api/scan") == "403"
    assert curl_code(f"-X POST {cookie} -H 'Origin: http://evil.example' {BASE_URL}/api/scan") == "403"
    assert curl_code(f"-X POST {cookie} -H 'Origin: {BASE_URL}' {BASE_URL}/api/scan") == "200"
    # Sans cookie ni jeton : 401 avant tout.
    assert curl_code(f"-X POST -H 'Content-Type: application/json' -d '{{}}' {BASE_URL}/api/scan") == "401"

    # SPA : index.html (repli pour les routes du client) et ressources `_nuxt` immuables.
    index = machine.succeed(f"curl -sf {BASE_URL}/")
    assert machine.succeed(f"curl -sf {BASE_URL}/jobs/1-1") == index
    asset = re.search(r'/_nuxt/[A-Za-z0-9._-]+\.js', index)
    assert asset, index
    headers = machine.succeed(f"curl -sf -D - -o /dev/null {BASE_URL}{asset.group(0)}").lower()
    assert "cache-control: public, max-age=31536000, immutable" in headers, headers
    headers = machine.succeed(f"curl -sf -D - -o /dev/null {BASE_URL}/").lower()
    assert "cache-control: no-cache" in headers, headers
    assert curl_code(f"{BASE_URL}/_nuxt/absent.js") == "404"

    # Job `apply` du démon : pkexec lancé par le démon (service utilisateur), règle polkit.
    helper(f"switch-to {GEN_BASE}")
    assert marker() == "A"
    job = json.loads(
        machine.succeed(
            f"curl -sf {bearer} -H 'Content-Type: application/json' "
            f"-d '{{\"kind\":\"apply\"}}' {BASE_URL}/api/jobs"
        )
    )["job"]
    job_url = f"{BASE_URL}/api/jobs/{job['id']}"
    machine.wait_until_succeeds(
        f"curl -sf {bearer} {job_url} | jq -e '.job.state != \"queued\" and .job.state != \"running\"'",
        timeout=120,
    )
    result = json.loads(machine.succeed(f"curl -sf {bearer} {job_url}"))
    assert result["job"]["state"] == "succeeded", result
    assert marker() == "B"

with subtest("CLI : generations et doctor"):
    gens = json.loads(machine.succeed(alice(f"{CLI} generations --json")))
    numbers = [g["number"] for g in gens]
    assert GEN_BASE in numbers and GEN_WRAPPED in numbers, gens
    assert any(g["booted"] and g["number"] == GEN_BASE for g in gens), gens
    assert any(g["current"] and g["number"] == GEN_WRAPPED for g in gens), gens
    status, out = machine.execute(alice(f"{CLI} doctor 2>&1"))
    print(out)
    # Ni échec (✗) ni code 1 : seuls des avertissements (zone de notification, git, jeton).
    assert status == 0 and "✗" not in out, out
    assert "✓ pkexec / sudo" in out, out
    assert "✓ propriétaire du dépôt : root ; votre utilisateur peut y écrire" in out, out
    assert "✓ écriture dans le dépôt système" in out, out
    assert f"✓ assistant privilégié : {HELPER}" in out, out
    assert f"✓ politique polkit : {POLICY}" in out, out
    assert "✓ démon : joignable" in out, out

with subtest("minuteur de la mise à niveau automatique"):
    timer = machine.succeed("cat /etc/systemd/user/nixos-flakes-upgrade.timer")
    assert "OnCalendar=daily" in timer and "Persistent=true" in timer, timer
    machine.succeed(alice("systemctl --user is-enabled nixos-flakes-upgrade.timer"))
    machine.succeed(alice("systemctl --user is-active nixos-flakes-upgrade.timer"))
