//! `nixos-flakes-helper` : assistant privilégié.
//!
//! Lancé en root (pkexec, sudo) pour UNE action choisie dans une liste fermée
//! (`nixos_flakes_core::helper::Verb`). Il ne lit ni l'environnement, ni la configuration de
//! l'utilisateur : le dépôt système vient uniquement de `/etc/nixos-flakes/config.toml`
//! (fichier root écrit par le module NixOS), sinon de `/etc/nixos`.
//!
//! Sortie : lignes ordinaires nettoyées et lignes marqueurs `\x1e…` (voir le protocole dans
//! `nixos_flakes_core::helper`). Code 0 seulement sur `done ok`, 2 pour un usage incorrect.

mod ops;
mod run;

use nixos_flakes_core::helper::{self, Done, Marker, Verb};
use std::process::ExitCode;

/// Verrou global : une seule action de l'assistant à la fois.
const LOCK_FILE: &str = "/run/nixos-flakes-helper.lock";

fn main() -> ExitCode {
    // SAFETY: geteuid n'a pas de précondition.
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("nixos-flakes-helper : doit être lancé en root (via pkexec ou sudo).");
        return ExitCode::from(1);
    }
    harden();

    let args: Option<Vec<String>> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().ok())
        .collect();
    let verb = match args.as_deref().map(helper::parse_args) {
        Some(Ok(v)) => v,
        _ => {
            eprintln!("{}", helper::USAGE);
            return ExitCode::from(helper::EXIT_USAGE as u8);
        }
    };

    let done = match acquire_lock() {
        Ok(_lock) => {
            let cancel = run::cancel_reader();
            let ctx = ops::Ctx::new(cancel);
            match verb {
                Verb::Apply(mode) => ctx.apply(mode),
                Verb::Rollback => ctx.rollback(),
                Verb::SwitchTo(n) => ctx.switch_to(n),
                Verb::Clean(policy) => ctx.clean(policy),
            }
        }
        Err(e) => Done::Failed(e),
    };
    let ok = done == Done::Ok;
    run::emit(&Marker::Done(done));
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Environnement minimal et connu, dossier `/`, umask 022 ; les signaux du terminal sont
/// ignorés (l'activation ne doit pas être interrompue par un Ctrl-C de la session).
fn harden() {
    // Processus encore monothread : modifier l'environnement est sûr.
    for (k, _) in std::env::vars_os() {
        std::env::remove_var(k);
    }
    std::env::set_var("PATH", "/run/current-system/sw/bin:/run/wrappers/bin");
    std::env::set_var("HOME", "/root");
    std::env::set_var("LANG", "C.UTF-8");
    let _ = std::env::set_current_dir("/");
    // SAFETY: umask et signal n'ont pas de précondition ; SIG_IGN est une disposition valide.
    unsafe {
        libc::umask(0o022);
        for sig in [libc::SIGINT, libc::SIGHUP, libc::SIGQUIT, libc::SIGTSTP] {
            libc::signal(sig, libc::SIG_IGN);
        }
    }
}

fn acquire_lock() -> Result<std::fs::File, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(LOCK_FILE)
        .map_err(|e| format!("verrou {LOCK_FILE} : {e}"))?;
    match f.try_lock() {
        Ok(()) => Ok(f),
        Err(_) => Err("une autre action de l'assistant privilégié est en cours".into()),
    }
}
