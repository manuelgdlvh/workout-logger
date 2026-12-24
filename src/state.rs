use std::sync::Arc;

pub(crate) struct AppState<D, P, T, B> {
    pub database: Arc<D>,
    pub poller: P,
    pub transcriber: T,
    pub builder: B,
}
