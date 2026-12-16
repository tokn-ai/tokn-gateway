use crate::progress::{ArchiveProgressEventHandler, ProgressEventHandler, ProgressLogEventHandler};
use std::io::IsTerminal;
use tokn_config::LoggingConfig;
use tokn_core::event::EventHandler;
use tokn_gateway::events::EventObservers;
use tokn_maintenance::ArchiveEventHandler;

fn progress_handlers(logging: &LoggingConfig) -> Vec<Box<dyn EventHandler>> {
  let mut handlers: Vec<Box<dyn EventHandler>> = Vec::new();
  match crate::logging::resolve_logs_dir(logging) {
    Ok(dir) => match ProgressLogEventHandler::new(&dir) {
      Ok(handler) => handlers.push(Box::new(handler)),
      Err(e) => tracing::warn!(path = %dir.display(), error = %e, "progress log disabled"),
    },
    Err(e) => tracing::warn!(error = %e, "progress log disabled"),
  }

  if std::io::stdout().is_terminal() {
    handlers.push(Box::new(ProgressEventHandler::new()));
  }

  handlers
}

pub fn maintenance_handlers() -> Vec<Box<dyn ArchiveEventHandler>> {
  let mut handlers: Vec<Box<dyn ArchiveEventHandler>> = Vec::new();
  if std::io::stdout().is_terminal() {
    handlers.push(Box::new(ArchiveProgressEventHandler::new()));
  }
  handlers
}

pub fn event_observers() -> EventObservers {
  EventObservers {
    requests: progress_handlers(&LoggingConfig::default()),
    maintenance: maintenance_handlers(),
  }
}
