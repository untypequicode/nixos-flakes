//! Notifications de bureau.

use crate::lock::InputChange;
use crate::proc;
use std::time::Duration;

/// Délai maximal de `notify-send`.
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(15);

/// Vrai si `new` contient des mises à jour qu'on ne connaissait pas dans `old`.
pub fn has_new_updates(old: Option<&[InputChange]>, new: &[InputChange]) -> bool {
    new.iter().any(|n| {
        !old.unwrap_or(&[])
            .iter()
            .any(|o| o.name == n.name && o.new_rev == n.new_rev)
    })
}

/// Titre et corps de la notification « mises à jour disponibles » (`repos` : nom, nombre).
pub fn updates_text(repos: &[(String, usize)]) -> (String, String) {
    let total: usize = repos.iter().map(|(_, n)| n).sum();
    let title = if total == 1 {
        "1 mise à jour disponible".to_string()
    } else {
        format!("{total} mises à jour disponibles")
    };
    let body = repos
        .iter()
        .map(|(name, n)| format!("{name} : {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    (title, body)
}

/// Arguments passés à `notify-send`.
fn args<'a>(title: &'a str, body: &'a str, critical: bool) -> [&'a str; 7] {
    let urgency = if critical { "critical" } else { "normal" };
    ["-a", "nixos-flakes", "-u", urgency, "--", title, body]
}

/// Envoie une notification avec `notify-send` ; les erreurs sont ignorées.
pub fn desktop(title: &str, body: &str, critical: bool) {
    // Délai court : un serveur de notifications bloqué ne doit rien figer.
    let _ = proc::output_timeout(
        "notify-send",
        &args(title, body, critical),
        None,
        &[],
        NOTIFY_TIMEOUT,
    );
}

/// Durée maximale d'attente d'un clic sur le bouton d'une notification.
const ACTION_WAIT: Duration = Duration::from_secs(30 * 60);

/// Clé de l'action « Ouvrir » transmise à `notify-send --action`.
const ACTION_KEY: &str = "open";

/// Arguments de `notify-send` avec un bouton d'action (`--wait` : attend la fermeture).
fn action_args(title: &str, body: &str, critical: bool, label: &str) -> Vec<String> {
    let urgency = if critical { "critical" } else { "normal" };
    vec![
        "-a".into(),
        "nixos-flakes".into(),
        "-u".into(),
        urgency.into(),
        format!("--action={ACTION_KEY}={label}"),
        "--wait".into(),
        "--".into(),
        title.into(),
        body.into(),
    ]
}

/// Notification avec un bouton `label` ; bloque jusqu'à sa fermeture (au plus 30 min) et
/// renvoie vrai si le bouton a été cliqué. Si `notify-send` ne connaît pas `--action`
/// (libnotify ancien), envoie une notification simple et renvoie faux.
pub fn desktop_with_action(title: &str, body: &str, critical: bool, label: &str) -> bool {
    let args = action_args(title, body, critical, label);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    match proc::output_timeout("notify-send", &refs, None, &[], ACTION_WAIT) {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim() == ACTION_KEY,
        Ok(_) => {
            desktop(title, body, critical);
            false
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{action_args, args, has_new_updates, updates_text};
    use crate::lock::InputChange;

    fn change(name: &str, rev: &str) -> InputChange {
        InputChange {
            name: name.into(),
            old_rev: None,
            new_rev: Some(rev.into()),
            old_date: None,
            new_date: None,
        }
    }

    #[test]
    fn new_updates_detection() {
        let old = [change("n", "1")];
        assert!(!has_new_updates(Some(&old), &[change("n", "1")]));
        assert!(has_new_updates(Some(&old), &[change("n", "2")]));
        assert!(has_new_updates(None, &[change("n", "1")]));
        assert!(!has_new_updates(None, &[]));
    }

    #[test]
    fn updates_wording() {
        let (t, b) = updates_text(&[("nixos".into(), 1)]);
        assert_eq!(t, "1 mise à jour disponible");
        assert_eq!(b, "nixos : 1");
        let (t, _) = updates_text(&[("a".into(), 2), ("b".into(), 1)]);
        assert_eq!(t, "3 mises à jour disponibles");
    }

    #[test]
    fn urgency_follows_flag() {
        assert_eq!(args("t", "b", true)[3], "critical");
        assert_eq!(args("t", "b", false)[3], "normal");
    }

    #[test]
    fn action_arguments() {
        let a = action_args("-t", "b", true, "Ouvrir");
        assert!(a.contains(&"--action=open=Ouvrir".to_string()));
        assert!(a.contains(&"--wait".to_string()));
        assert_eq!(&a[a.len() - 3..], ["--", "-t", "b"]);
    }

    #[test]
    fn title_and_body_come_after_separator() {
        let a = args("-titre", "corps", false);
        assert_eq!(&a[4..], ["--", "-titre", "corps"]);
    }
}
