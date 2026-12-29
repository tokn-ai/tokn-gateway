use super::{Picker, Step};
use crossterm::{
  cursor::{Hide, MoveTo, Show},
  event::{self, Event},
  execute, queue,
  style::Print,
  terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::io::{self, Write};

pub(super) struct Menu {
  pub title: String,
  pub items: Vec<String>,
  pub cursor: usize,
  pub help: &'static str,
}

impl Menu {
  fn lines(&self, height: usize) -> Vec<String> {
    let capacity = height.saturating_sub(4).max(1);
    let start = self
      .cursor
      .saturating_sub(capacity / 2)
      .min(self.items.len().saturating_sub(capacity));
    let mut lines = vec![self.title.clone()];
    if self.items.is_empty() {
      lines.push("  No matches. Esc clears the filter.".into());
    }
    for (index, item) in self.items.iter().enumerate().skip(start).take(capacity) {
      let marker = if index == self.cursor { '>' } else { ' ' };
      lines.push(format!("{marker} {item}"));
    }
    lines.push(String::new());
    lines.push(self.help.into());
    lines.push("Esc Back · Ctrl+C Exit without saving".into());
    lines
  }

  fn draw(&self, out: &mut impl Write) -> io::Result<()> {
    let (width, height) = terminal::size()?;
    queue!(out, MoveTo(0, 0), Clear(ClearType::All))?;
    for (y, mut line) in self.lines(height.into()).into_iter().take(height.into()).enumerate() {
      line.retain(|ch| !ch.is_control());
      let text = console::truncate_str(&line, width.saturating_sub(1).into(), "…");
      queue!(out, MoveTo(0, y as u16), Print(text))?;
    }
    out.flush()
  }
}

struct Terminal;

impl Drop for Terminal {
  fn drop(&mut self) {
    let _ = execute!(io::stdout(), Show, LeaveAlternateScreen);
    let _ = terminal::disable_raw_mode();
  }
}

pub(super) fn run(picker: &mut Picker) -> io::Result<Option<bool>> {
  terminal::enable_raw_mode()?;
  let _guard = Terminal;
  let mut out = io::stdout().lock();
  execute!(out, EnterAlternateScreen, Hide)?;
  loop {
    picker.menu().draw(&mut out)?;
    if let Event::Key(key) = event::read()? {
      match picker.key(key) {
        Step::Continue => {}
        Step::Cancel => return Ok(None),
        Step::Save { reload } => return Ok(Some(reload)),
      }
    }
  }
}
