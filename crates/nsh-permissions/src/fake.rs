use std::{
    collections::{HashMap, VecDeque},
    future::pending,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use tokio::sync::oneshot;

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::Permission,
    status::Status,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestMode {
    Scripted,
    Never,
    Twice,
    WaitForTest,
}

enum Setup {
    Ready(Result<Status, PermissionsError>),
    Never,
    Twice(Result<Status, PermissionsError>),
    Waiting(oneshot::Receiver<Result<Status, PermissionsError>>),
}

struct FakeState {
    mode: RequestMode,
    fail_next: Option<PermissionsError>,
    checks: HashMap<Permission, Result<Status, PermissionsError>>,
    requests: HashMap<Permission, VecDeque<Result<Status, PermissionsError>>>,
    last_answer: HashMap<Permission, Result<Status, PermissionsError>>,
    settings: HashMap<Permission, Result<(), PermissionsError>>,
    waiting: HashMap<Permission, oneshot::Sender<Result<Status, PermissionsError>>>,
    started: usize,
}

#[derive(Clone)]
pub struct FakeBackend {
    state: Arc<Mutex<FakeState>>,
}

impl Default for FakeBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeBackend {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(FakeState {
                mode: RequestMode::Scripted,
                fail_next: None,
                checks: HashMap::new(),
                requests: HashMap::new(),
                last_answer: HashMap::new(),
                settings: HashMap::new(),
                waiting: HashMap::new(),
                started: 0,
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_check(&self, kind: Permission, answer: Result<Status, PermissionsError>) {
        self.lock().checks.insert(kind, answer);
    }

    pub fn set_request_answer(&self, kind: Permission, answer: Result<Status, PermissionsError>) {
        self.lock()
            .requests
            .entry(kind)
            .or_default()
            .push_back(answer);
    }

    pub fn set_open_settings(&self, kind: Permission, answer: Result<(), PermissionsError>) {
        self.lock().settings.insert(kind, answer);
    }

    pub fn hold_requests_for_the_test(&self) {
        self.lock().mode = RequestMode::WaitForTest;
    }

    pub fn answer_requests_at_once(&self) {
        self.lock().mode = RequestMode::Scripted;
    }

    pub fn never_answer_requests(&self) {
        self.lock().mode = RequestMode::Never;
    }

    pub fn answer_requests_twice(&self) {
        self.lock().mode = RequestMode::Twice;
    }

    pub fn fail_next_request(&self, error: PermissionsError) {
        self.lock().fail_next = Some(error);
    }

    pub fn request_pending(&self, kind: Permission) -> bool {
        self.lock().waiting.contains_key(&kind)
    }

    pub fn finish_request(
        &self,
        kind: Permission,
        answer: Result<Status, PermissionsError>,
    ) -> bool {
        match self.lock().waiting.remove(&kind) {
            Some(sender) => sender.send(answer).is_ok(),
            None => false,
        }
    }

    pub fn requests_started(&self) -> usize {
        self.lock().started
    }
}

impl PermissionBackend for FakeBackend {
    fn check(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .checks
                .get(&kind)
                .cloned()
                .unwrap_or(Ok(Status::Granted))
        })
    }

    fn request(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            let setup = {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(error) = state.fail_next.take() {
                    return Err(error);
                }
                state.started += 1;
                let answer = next_answer(&mut state, kind);
                match state.mode {
                    RequestMode::Scripted => Setup::Ready(answer),
                    RequestMode::Never => Setup::Never,
                    RequestMode::Twice => Setup::Twice(answer),
                    RequestMode::WaitForTest => {
                        let (sender, receiver) = oneshot::channel();
                        state.waiting.insert(kind, sender);
                        Setup::Waiting(receiver)
                    }
                }
            };
            match setup {
                Setup::Ready(answer) => answer,
                Setup::Never => pending().await,
                Setup::Twice(answer) => {
                    let (sender, receiver) = oneshot::channel();
                    let slot = Arc::new(Mutex::new(Some(sender)));
                    for _ in 0..2 {
                        if let Some(sender) =
                            slot.lock().unwrap_or_else(PoisonError::into_inner).take()
                        {
                            let _ = sender.send(answer.clone());
                        }
                    }
                    receiver
                        .await
                        .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
                }
                Setup::Waiting(receiver) => {
                    let _guard = WaitGuard {
                        state: Arc::clone(&state),
                        kind,
                    };
                    receiver
                        .await
                        .unwrap_or_else(|_| Err(PermissionsError::new(ErrorKind::Backend)))
                }
            }
        })
    }

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .settings
                .get(&kind)
                .cloned()
                .unwrap_or(Ok(()))
        })
    }
}

fn next_answer(state: &mut FakeState, kind: Permission) -> Result<Status, PermissionsError> {
    if let Some(answer) = state.requests.get_mut(&kind).and_then(VecDeque::pop_front) {
        state.last_answer.insert(kind, answer.clone());
        return answer;
    }
    state
        .last_answer
        .get(&kind)
        .cloned()
        .unwrap_or(Ok(Status::Granted))
}

struct WaitGuard {
    state: Arc<Mutex<FakeState>>,
    kind: Permission,
}

impl Drop for WaitGuard {
    fn drop(&mut self) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waiting
            .remove(&self.kind);
    }
}
