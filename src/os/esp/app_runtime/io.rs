//! Perform app I/O outside the guest thread. Reserve separate capacity for
//! interactive work so a slow service cannot consume every worker.
use super::{access, store::AppStore};
use mintley::{
    api::request::{Request, Status},
    os::{access::Subject, apps::UserAppId, workers::Workers},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::Receiver,
};

type Outcome = Result<Vec<u8>, Status>;
pub(super) type Pool = Workers<Outcome, 2>;

pub(super) struct Operation {
    cancelled: Arc<AtomicBool>,
    pub response: Receiver<Outcome>,
}

impl Operation {
    pub fn start(
        workers: &mut Pool,
        id: UserAppId,
        subject: Subject,
        request: &Request,
        foreground: bool,
        deadline_ms: u64,
    ) -> Result<Self, Status> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let check = Arc::clone(&cancelled);
        let request = request.clone();
        let response = workers
            .submit(move || {
                let current = || !check.load(Ordering::Acquire) && super::now_ms() < deadline_ms;
                if !current() {
                    return Err(Status::Cancelled);
                }
                AppStore::open()
                    .map_err(|_| Status::Failed)?
                    .with_subject(id, subject, || Ok(()))
                    .map_err(|_| Status::Cancelled)?;
                access::execute_checked(subject, &request, foreground, current)
            })
            .map_err(|_| Status::Capacity)?;
        Ok(Self {
            cancelled,
            response,
        })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        self.cancel();
    }
}
