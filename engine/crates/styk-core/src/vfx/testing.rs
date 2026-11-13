//! A one-shot failure at the session boundary; production handlers and rollback still run.
//! Thread-local so concurrent harnesses cannot affect each other's documents.
use std::cell::RefCell;
thread_local! { static ROW_MODELS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
pub(crate) fn reset_projection() {
    ROW_MODELS.with(|n| n.set(0));
}
pub(crate) fn row_model() {
    ROW_MODELS.with(|n| n.set(n.get() + 1));
}
pub(crate) fn projection_models() -> usize {
    ROW_MODELS.with(|n| n.get())
}
impl super::Panel {
    pub fn projected_row_models(&self) -> usize {
        self.projection_models()
    }
}
thread_local! { static FAILURE: RefCell<Option<(&'static str, usize, bool)>> = const { RefCell::new(None) }; }
pub fn fail_call(method: &'static str, occurrence: usize, busy: bool) {
    assert!(occurrence > 0);
    FAILURE.with(|f| *f.borrow_mut() = Some((method, occurrence, busy)));
}
pub(crate) fn take(method: &str) -> Option<crate::i18n::Msg> {
    FAILURE.with(|f| {
        let mut failure = f.borrow_mut();
        let (expected, left, busy) = failure.as_mut()?;
        if *expected != method {
            return None;
        }
        *left -= 1;
        if *left != 0 {
            return None;
        }
        let message = crate::i18n::Msg::new(if *busy {
            crate::documents::DocumentsError::Busy.message_key()
        } else {
            "errors.editorVfx.theEffectNoLongerExists"
        });
        *failure = None;
        Some(message)
    })
}
