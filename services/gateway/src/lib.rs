//! Gateway process supervision and coordination of public listeners, workers and persistence.

pub mod progress;

// The lightweight desktop supervisor and the full gateway must agree on how
// long a worker may keep draining after its listeners have stopped.
#[cfg(any(unix, feature = "runtime"))]
const PERSISTENCE_DRAIN_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

#[cfg(unix)]
pub mod status;
#[cfg(unix)]
pub mod supervision;

#[cfg(feature = "runtime")]
pub mod events;
#[cfg(feature = "runtime")]
mod reload;
#[cfg(feature = "runtime")]
pub use reload::{ConfigStatus, ConfigUpdates, ConfigWatch};
#[cfg(feature = "runtime")]
pub mod runtime;
#[cfg(feature = "runtime")]
mod shutdown;
#[cfg(feature = "runtime")]
pub use shutdown::finish_events;
#[cfg(feature = "runtime")]
mod startup;
#[cfg(feature = "runtime")]
pub use startup::serve;

#[cfg(all(unix, feature = "runtime"))]
pub mod control;
#[cfg(all(unix, feature = "runtime"))]
pub mod frontend;
#[cfg(all(unix, feature = "runtime"))]
mod ingress;
#[cfg(all(unix, feature = "runtime"))]
pub mod split;
