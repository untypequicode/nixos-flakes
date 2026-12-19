//! Sortie du protocole et lancement des processus enfants de l'assistant.

use nixos_flakes_core::helper::{sanitize_line, Marker, Step};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

/// Écrit une ligne sur stdout ; une erreur (lecteur parti) est ignorée : l'action continue.
fn write_line(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(line.as_bytes());
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

/// Ligne ordinaire, nettoyée (jamais interprétable comme marqueur).
pub fn say(line: &str) {
    write_line(&sanitize_line(line));
}

/// Ligne marqueur.
pub fn emit(m: &Marker) {
    write_line(&m.to_line());
}

pub fn step(s: Step) {
    emit(&Marker::Step(s));
}

/// Lit stdin ligne à ligne : seule `cancel` lève le drapeau ; la fin de stdin n'interrompt rien.
pub fn cancel_reader() -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    let f = flag.clone();
    thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut line = String::new();
        loop {
            line.clear();
            match stdin.lock().read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if line.trim() == "cancel" => f.store(true, Ordering::Release),
                Ok(_) => {}
            }
        }
    });
    flag
}

/// Commande enfant : stdin nul, groupe de processus propre, signaux par défaut.
pub fn command(program: &str, args: &[&str]) -> Command {
    let mut c = Command::new(program);
    c.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    // SAFETY: seul `signal` (async-signal-safe) est appelé entre fork et exec.
    unsafe {
        c.pre_exec(|| {
            for sig in [
                libc::SIGINT,
                libc::SIGHUP,
                libc::SIGQUIT,
                libc::SIGTSTP,
                libc::SIGPIPE,
            ] {
                libc::signal(sig, libc::SIG_DFL);
            }
            Ok(())
        });
    }
    c
}

/// Échec du lancement ou annulation.
#[derive(Debug, PartialEq, Eq)]
pub enum RunError {
    Spawn(String),
    Cancelled,
}

/// Lance `cmd` : stderr est transmis ligne à ligne ; stdout aussi, sauf si `capture`
/// (lignes alors renvoyées). Si `cancel` est fourni, il est scruté et, levé, le groupe
/// de processus est terminé.
pub fn run(
    mut cmd: Command,
    capture: bool,
    cancel: Option<&AtomicBool>,
) -> Result<(ExitStatus, Vec<String>), RunError> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd
        .spawn()
        .map_err(|e| RunError::Spawn(format!("impossible de lancer {program} : {e}")))?;
    let (tx, rx) = mpsc::channel::<(bool, String)>();
    if let Some(s) = child.stdout.take() {
        pump(s, true, tx.clone());
    }
    if let Some(s) = child.stderr.take() {
        pump(s, false, tx.clone());
    }
    drop(tx);
    let mut captured = Vec::new();
    let mut open = true;
    loop {
        if open {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok((true, l)) if capture => captured.push(l),
                Ok((_, l)) => say(&l),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => open = false,
            }
        } else {
            thread::sleep(Duration::from_millis(100));
        }
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            kill_group(&mut child);
            return Err(RunError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                // Reste de la sortie, sans attendre un petit-fils qui garderait les tubes.
                let grace = Instant::now() + Duration::from_secs(2);
                while let Some(left) = grace.checked_duration_since(Instant::now()) {
                    match rx.recv_timeout(left) {
                        Ok((true, l)) if capture => captured.push(l),
                        Ok((_, l)) => say(&l),
                        Err(_) => break,
                    }
                }
                return Ok((status, captured));
            }
            Ok(None) => {}
            Err(e) => return Err(RunError::Spawn(format!("{program} : {e}"))),
        }
    }
}

/// SIGTERM au groupe, puis SIGKILL après 10 s.
fn kill_group(child: &mut Child) {
    let Ok(pgid) = i32::try_from(child.id()) else {
        return;
    };
    // SAFETY: kill vers un groupe que nous avons créé (process_group(0) : pgid = pid).
    unsafe {
        libc::kill(-pgid, libc::SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
    // SAFETY: idem.
    unsafe {
        libc::kill(-pgid, libc::SIGKILL);
    }
    let _ = child.wait();
}

fn pump<R: std::io::Read + Send + 'static>(r: R, stdout: bool, tx: mpsc::Sender<(bool, String)>) {
    thread::spawn(move || {
        let mut r = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match r.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let s = String::from_utf8_lossy(&buf);
                    if tx
                        .send((stdout, s.trim_end_matches(['\n', '\r']).to_string()))
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });
}

/// Lance et attend ; `Err` lisible si le lancement échoue ou si le code est non nul.
pub fn run_ok(program: &str, args: &[&str]) -> Result<(), String> {
    match run(command(program, args), false, None) {
        Ok((s, _)) if s.success() => Ok(()),
        Ok((s, _)) => Err(format!("{program} a échoué ({s})")),
        Err(RunError::Spawn(e)) => Err(e),
        Err(RunError::Cancelled) => Err(format!("{program} annulé")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_stdout_and_reports_status() {
        let (s, out) = run(
            command("sh", &["-c", "echo /nix/store/x; exit 0"]),
            true,
            None,
        )
        .unwrap();
        assert!(s.success());
        assert_eq!(out, vec!["/nix/store/x"]);
        assert!(run_ok("sh", &["-c", "exit 3"]).is_err());
        assert!(run_ok("/nonexistent/prog", &[]).is_err());
    }

    #[test]
    fn child_has_null_stdin_and_own_group() {
        let (_, out) = run(
            command(
                "sh",
                &[
                    "-c",
                    "read x || echo eof; ps -o pgid= -p $$ | tr -d ' '; echo $$",
                ],
            ),
            true,
            None,
        )
        .unwrap();
        assert_eq!(out[0], "eof");
        if out.len() == 3 {
            assert_eq!(out[1], out[2], "pgid = pid");
        }
    }

    #[test]
    fn cancel_kills_process_group() {
        let flag = AtomicBool::new(true);
        let t = Instant::now();
        let r = run(
            command("sh", &["-c", "sleep 30 & sleep 30"]),
            true,
            Some(&flag),
        );
        assert_eq!(r.unwrap_err(), RunError::Cancelled);
        assert!(t.elapsed() < Duration::from_secs(10));
    }
}
