//! One exclusive document-worker call, with a retained receipt and no polling timer.
use super::*;
use crate::documents::{DocumentsError, HostError, JobId, Request};

#[derive(Default)]
pub(super) struct Lane {
    flight: Option<JobId>,
    call: Option<(&'static str, Call)>,
    result: Option<Result<crate::engine::CallAnswer, Msg>>,
}
impl Lane {
    pub fn idle(&self) -> bool {
        self.flight.is_none() && self.result.is_none()
    }
}
impl Panel {
    pub(super) fn drain_call(&mut self, session: &mut Session) -> Result<(), Msg> {
        if self.calls.flight.is_some() {
            return Err(Msg::new(DocumentsError::Busy.message_key()));
        }
        self.calls.call = None;
        self.calls.result.take().map_or(Ok(()), |result| {
            result.and_then(|answer| session.take(answer)).map(|_| ())
        })
    }
    pub(crate) fn call_pending(&self) -> bool {
        self.calls.flight.is_some()
    }
    pub(crate) fn completed(&mut self, result: Result<crate::engine::CallAnswer, Msg>) {
        if self.calls.flight.take().is_some() {
            self.calls.result = Some(result);
        }
    }
    pub(super) fn invoke(
        &mut self,
        documents: &mut Documents,
        session: &mut Session,
        id: DocumentId,
        phase: &'static str,
        call: &Call,
        draws: &[Draw],
    ) -> Result<Value, Msg> {
        if self.calls.flight.is_some() {
            return Err(Msg::new(DocumentsError::Busy.message_key()));
        }
        if let Some(result) = self.calls.result.take() {
            let result = result.and_then(|answer| session.take(answer));
            let old = self.calls.call.take();
            if old
                .as_ref()
                .is_some_and(|(p, c)| *p == phase && c.method == call.method && c.args == call.args)
            {
                return result;
            }
            // A newer preview or Escape may supersede an admitted call. Consume its receipt
            // before admitting the replacement; a failed preview still cancels the gesture.
            if result.is_err() && phase != "cleanup" && phase != "settle" {
                return result;
            }
        }
        #[cfg(feature = "testing")]
        if let Some(error) = super::super::testing::take(call.method) {
            return Err(error);
        }
        let value = object([
            ("method", Value::str(call.method)),
            ("args", Value::array(call.args.clone())),
        ]);
        let request = Request::Call {
            document: id,
            method: "@vfx".into(),
            args: vec![value],
            view: super::super::draws::view(draws),
        };
        match documents.dispatch(request) {
            Ok(crate::documents::Effect::Started(job)) => {
                self.calls.flight = Some(job);
                self.calls.call = Some((phase, call.clone()));
                Err(Msg::new(DocumentsError::Busy.message_key()))
            }
            Err((HostError::Documents(DocumentsError::Busy), _)) => {
                Err(Msg::new(DocumentsError::Busy.message_key()))
            }
            Err((error, _)) => {
                Err(Msg::new("native.vfx.operationFailed").with("detail", error.to_string()))
            }
            Ok(_) => Err(recipes::missing()),
        }
    }
}
