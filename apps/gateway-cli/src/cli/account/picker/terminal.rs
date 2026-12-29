use super::{Picker, Step};
use crossterm::{
  cursor::{Hide, MoveUp, Show},
  event::{self, Event},
  execute, queue,
  style::Print,
  terminal::{self, Clear, ClearType},
};
use std::io::{self, BufWriter, Write};

pub(super) struct Menu {
  pub title: String,
  pub items: Vec<String>,
  pub cursor: usize,
  pub help: &'static str,
}

impl Menu {
  fn lines(&self, height: usize) -> Vec<String> {
    // Keep the command and its context visible even with a large account pool.
    let capacity = (height / 2).saturating_sub(3).clamp(1, 7);
    let start = self
      .cursor
      .saturating_sub(capacity / 2)
      .min(self.items.len().saturating_sub(capacity));
    let mut title = self.title.clone();
    if self.items.len() > capacity {
      title.push_str(&format!(" · {}/{}", self.cursor + 1, self.items.len()));
    }
    let mut lines = Vec::new();
    if height >= 3 {
      lines.push(title);
    }
    if self.items.is_empty() {
      lines.push("  No matches. Esc clears the filter.".into());
    }
    for (index, item) in self.items.iter().enumerate().skip(start).take(capacity) {
      let marker = if index == self.cursor { '>' } else { ' ' };
      lines.push(format!("{marker} {item}"));
    }
    if height >= 5 {
      lines.push(self.help.into());
    }
    if height >= 4 {
      lines.push("Esc Back · Ctrl+C Exit without saving".into());
    }
    lines
  }
}

// Always return to the start of the prompt. Clearing from there also handles
// lines that wrapped when the terminal narrowed between keystrokes.
fn redraw(out: &mut impl Write, lines: &[String], width: u16) -> io::Result<()> {
  queue!(out, Clear(ClearType::FromCursorDown))?;
  for (index, line) in lines.iter().enumerate() {
    if index > 0 {
      queue!(out, Print("\r\n"))?;
    }
    let clean: String = line.chars().filter(|ch| !ch.is_control()).collect();
    let text = console::truncate_str(&clean, width.saturating_sub(1).into(), "…");
    queue!(out, Print(text))?;
  }
  if lines.len() > 1 {
    queue!(out, MoveUp((lines.len() - 1) as u16))?;
  }
  queue!(out, Print("\r"))?;
  out.flush()
}

struct Terminal;

impl Drop for Terminal {
  fn drop(&mut self) {
    let _ = execute!(io::stdout(), Clear(ClearType::FromCursorDown), Show);
    let _ = terminal::disable_raw_mode();
  }
}

pub(super) fn run(picker: &mut Picker) -> io::Result<Option<bool>> {
  terminal::enable_raw_mode()?;
  let _guard = Terminal;
  let mut out = BufWriter::new(io::stdout().lock());
  execute!(out, Hide)?;
  loop {
    let (width, height) = terminal::size()?;
    redraw(&mut out, &picker.menu().lines(height.into()), width)?;
    if let Event::Key(key) = event::read()? {
      match picker.key(key) {
        Step::Continue => {}
        Step::Cancel => return Ok(None),
        Step::Save { reload } => return Ok(Some(reload)),
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn long_lists_scroll_inside_a_compact_prompt() {
    let mut menu = Menu {
      title: "Accounts".into(),
      items: (1..=80).map(|i| format!("Account {i}")).collect(),
      cursor: 0,
      help: "Space Toggle",
    };
    for cursor in [0, 42, 79] {
      menu.cursor = cursor;
      for height in [1, 2, 4, 8, 12, 24, 90] {
        let lines = menu.lines(height);
        assert!(lines.len() <= 10 && lines.len() <= height);
        assert!(lines.contains(&format!("> Account {}", cursor + 1)));
      }
    }
    assert_eq!(menu.lines(24)[0], "Accounts · 80/80");
  }

  #[cfg(unix)]
  #[test]
  fn redraw_stays_relative_to_the_prompt_and_prevents_wrapping() {
    let mut output = Vec::new();
    let lines = ["Accounts".into(), "foo\r\nbar".into(), "1234567890".into()];
    redraw(&mut output, &lines, 10).unwrap();
    assert_eq!(
      String::from_utf8(output).unwrap(),
      "\x1b[JAccounts\r\nfoobar\r\n12345678…\x1b[2A\r"
    );
  }
}
