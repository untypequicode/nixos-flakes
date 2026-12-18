//! Annulation coopérative des commandes longues.
//!
//! Le démon exécute chaque opération (job) sur un thread bloquant dans une portée
//! d'annulation ([`scope`]) : tant que le drapeau n'est pas levé, rien ne change ; dès qu'il
//! l'est, la commande en cours lancée par la bibliothèque (`nix`, `git`) reçoit SIGTERM (son
//! groupe de processus entier), puis SIGKILL après un délai, et la fonction appelante renvoie
//! [`crate::Error::Cancelled`]. L'assistant privilégié reçoit `cancel` sur son entrée standard
//! (seulement pris en compte pendant la construction). Hors portée (CLI), aucun effet.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

thread_local! {
    static FLAG: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// Exécute `f` avec `flag` comme drapeau d'annulation du thread courant.
pub fn scope<T>(flag: Arc<AtomicBool>, f: impl FnOnce() -> T) -> T {
    struct Reset(Option<Arc<AtomicBool>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            let prev = self.0.take();
            FLAG.with(|c| *c.borrow_mut() = prev);
        }
    }
    let prev = FLAG.with(|c| c.borrow_mut().replace(flag));
    let _reset = Reset(prev);
    f()
}

/// Drapeau de la portée courante (s'il y en a une).
pub fn current() -> Option<Arc<AtomicBool>> {
    FLAG.with(|c| c.borrow().clone())
}

/// Vrai si une portée d'annulation est active sur ce thread.
pub(crate) fn active() -> bool {
    FLAG.with(|c| c.borrow().is_some())
}

/// Vrai si l'annulation a été demandée dans la portée courante.
pub fn requested() -> bool {
    FLAG.with(|c| {
        c.borrow()
            .as_ref()
            .is_some_and(|f| f.load(Ordering::Acquire))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_sets_and_restores_flag() {
        assert!(!active());
        let f = Arc::new(AtomicBool::new(false));
        scope(f.clone(), || {
            assert!(active());
            assert!(!requested());
            f.store(true, Ordering::Release);
            assert!(requested());
            let inner = Arc::new(AtomicBool::new(false));
            scope(inner, || assert!(!requested()));
            assert!(requested());
        });
        assert!(!active());
        assert!(!requested());
    }

    #[test]
    fn running_command_is_killed_on_cancel() {
        let f = Arc::new(AtomicBool::new(false));
        let f2 = f.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            f2.store(true, Ordering::Release);
        });
        let start = std::time::Instant::now();
        let r = scope(f, || crate::proc::run("sleep", &["30"], None, &mut |_| {}));
        assert!(matches!(r, Err(crate::Error::Cancelled)), "{r:?}");
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
    }
}
