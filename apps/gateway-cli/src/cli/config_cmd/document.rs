//! Comment-preserving key traversal shared by config get, set, and unset.

use anyhow::{anyhow, bail, Result};
use toml_edit::{DocumentMut, Item, Table, TableLike};

pub(super) fn lookup<'a>(doc: &'a DocumentMut, segments: &[String]) -> Option<&'a Item> {
  lookup_in_table(doc.as_table(), segments)
}

fn lookup_in_table<'a>(table: &'a dyn TableLike, segments: &[String]) -> Option<&'a Item> {
  let (head, rest) = segments.split_first()?;
  let mut item = table.get(head)?;
  for segment in rest {
    item = item.as_table_like()?.get(segment)?;
  }
  Some(item)
}

pub(super) fn insert(doc: &mut DocumentMut, segments: &[String], new: Item) -> Result<()> {
  insert_into_table(doc.as_table_mut(), segments, new)
}

fn insert_into_table(table: &mut dyn TableLike, segments: &[String], mut new: Item) -> Result<()> {
  let Some((head, rest)) = segments.split_first() else {
    bail!("empty key");
  };
  if rest.is_empty() {
    if let Some(existing) = table.get_mut(head) {
      // Replacing through TableLike::insert reformats the key. Mutate only the
      // value and retain its surrounding whitespace and trailing comments.
      if let (Some(old_value), Some(new_value)) = (existing.as_value(), new.as_value_mut()) {
        *new_value.decor_mut() = old_value.decor().clone();
      }
      *existing = new;
    } else {
      table.insert(head, new);
    }
    return Ok(());
  }

  if table.get(head).is_none() {
    // TableLike converts this to an inline table when the parent is inline.
    table.insert(head, Item::Table(Table::new()));
  }
  let next = table
    .get_mut(head)
    .and_then(Item::as_table_like_mut)
    .ok_or_else(|| anyhow!("`{head}` is not a table"))?;
  insert_into_table(next, rest, new)
}

pub(super) fn remove(doc: &mut DocumentMut, segments: &[String]) -> bool {
  remove_from_table(doc.as_table_mut(), segments)
}

fn remove_from_table(table: &mut dyn TableLike, segments: &[String]) -> bool {
  let Some((head, rest)) = segments.split_first() else {
    return false;
  };
  if rest.is_empty() {
    return table.remove(head).is_some();
  }
  let Some(inner) = table.get_mut(head).and_then(Item::as_table_like_mut) else {
    return false;
  };
  remove_from_table(inner, rest)
}
