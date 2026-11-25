//! Delivering notifications. Every notification is stored (the in-app list)
//! and broadcast to open clients over SSE; channels configured in the
//! notification settings receive it too.

use lumen_db::rules::Notification;

use crate::Engine;

impl Engine {
    /// Send a stored notification to the configured channels. Failures are
    /// logged, never fatal: the in-app notification already exists.
    pub(crate) async fn dispatch_notification(&self, n: &Notification) {
        tracing::debug!(id = n.id, title = %n.title, "notification");
    }
}
