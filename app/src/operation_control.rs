//! Cooperative cancel and pause for queued/native file work; no polling thread.
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
/// One operation's controls, shared with the interface.
#[derive(Default)]
pub struct Control {
    cancelled: AtomicBool,
    paused: AtomicBool,
}
impl Control {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    pub fn pause(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}
pub type Token = Arc<Control>;
thread_local! { static CURRENT: RefCell<Option<Token>> = const { RefCell::new(None) }; }
pub struct Scope(Option<Token>);
pub fn enter(token: Token) -> Scope {
    Scope(CURRENT.with(|current| current.replace(Some(token))))
}
impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.with(|current| current.replace(self.0.take()));
    }
}
pub fn cancelled() -> bool {
    CURRENT.with(|current| current.borrow().as_ref().is_some_and(|token| token.stopped()))
}
/// Waits here while the operation is paused, then says whether to go on.
pub fn check() -> Result<(), String> {
    let token = CURRENT.with(|current| current.borrow().clone());
    if let Some(token) = &token {
        while token.paused() && !token.stopped() {
            rest();
        }
    }
    if token.is_some_and(|token| token.stopped()) {
        Err("File operation cancelled.".into())
    } else {
        Ok(())
    }
}
/// A tenth of a second, still answering messages other windows send: the
/// file worker is a single-threaded apartment, and one that never answers
/// would hold up anything that broadcasts to every window.
fn rest() {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        MsgWaitForMultipleObjectsEx(0, std::ptr::null(), 100, QS_SENDMESSAGE, 0);
        let mut message = std::mem::zeroed::<MSG>();
        PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    #[test]
    fn a_paused_operation_waits_until_resumed() {
        let token = Token::default();
        token.pause(true);
        let other = token.clone();
        let resume = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            other.pause(false);
        });
        let _scope = enter(token);
        let began = Instant::now();
        assert!(check().is_ok());
        assert!(began.elapsed() >= Duration::from_millis(140));
        resume.join().unwrap();
    }
    #[test]
    fn stopping_a_paused_operation_ends_the_wait() {
        let token = Token::default();
        token.pause(true);
        token.cancel();
        let _scope = enter(token);
        assert!(check().is_err() && cancelled());
    }
}
