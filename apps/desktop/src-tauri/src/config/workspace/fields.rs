use serde::Serialize;
use toml_edit::Item;

#[derive(Debug, Serialize)]
pub(super) struct ConfigField {
  path: Vec<String>,
  label: String,
  kind: FieldKind,
  value: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum FieldKind {
  Boolean,
  Integer,
  Text,
}

use FieldKind::{Boolean, Integer, Text};

type Definition = (&'static str, &'static str, FieldKind);

const LOGGING: &[Definition] = &[
  ("level", "Log level", Text),
  ("format", "Format", Text),
  ("target", "Output", Text),
  ("dir", "Log directory", Text),
  ("ansi", "ANSI colors", Boolean),
  ("include_spans", "Include spans", Boolean),
];

const PERSISTENCE: &[Definition] = &[
  ("enabled", "Enable persistence", Boolean),
  ("usage_db_path", "Usage database", Text),
  ("sessions_db_path", "Sessions database", Text),
  ("requests_dir", "Request directory", Text),
  ("record_sessions", "Record sessions", Boolean),
  ("record_request_bodies", "Record request bodies", Boolean),
  ("body_max_bytes", "Maximum stored body bytes", Integer),
  ("body_delta_depth", "Maximum body delta depth", Integer),
  ("body_delta_window", "Body delta window", Integer),
  ("write_queue_capacity", "Write queue capacity", Integer),
  ("archive_extension", "Archive format", Text),
];

const ARCHIVE: &[Definition] = &[
  ("archive_after_days", "Archive after days", Integer),
  ("prune_after_days", "Prune after days", Integer),
];

pub(super) fn section_fields(section: &str, item: Option<&Item>) -> Vec<ConfigField> {
  let mut fields = Vec::new();
  match section {
    "server" => append(
      &mut fields,
      item,
      &[],
      &[
        ("host", "Listen host", Text),
        ("port", "Listen port", Integer),
        ("cors.enabled", "Enable CORS", Boolean),
        ("cors.allow_localhost", "Allow localhost origins", Boolean),
      ],
    ),
    "proxy_mode" => append(
      &mut fields,
      item,
      &[],
      &[
        ("host", "Proxy host", Text),
        ("port", "Proxy port", Integer),
        ("route_mode", "Route mode", Text),
        ("ca_dir", "CA directory", Text),
      ],
    ),
    "api_key" => append(
      &mut fields,
      item,
      &[],
      &[("enabled", "Require client API keys", Boolean)],
    ),
    "proxy" => append(
      &mut fields,
      item,
      &[],
      &[("url", "Proxy URL", Text), ("system", "Use system proxy", Boolean)],
    ),
    "logging" => append(&mut fields, item, &[], LOGGING),
    "db" | "usage" => append(&mut fields, item, &[], PERSISTENCE),
    "service" => {
      append(&mut fields, item, &["logging"], LOGGING);
      append(&mut fields, item, &["persistence"], PERSISTENCE);
      append(&mut fields, item, &["persistence"], ARCHIVE);
      append(
        &mut fields,
        item,
        &["request_limits"],
        &[
          ("max_wire_bytes", "Maximum wire bytes", Integer),
          ("max_decoded_bytes", "Maximum decoded bytes", Integer),
        ],
      );
      append(
        &mut fields,
        item,
        &["outbound"],
        &[
          ("proxy_url", "Outbound proxy URL", Text),
          ("use_system_proxy", "Use system proxy", Boolean),
        ],
      );
      append(
        &mut fields,
        item,
        &["models"],
        &[("enabled", "Refresh models", Boolean)],
      );
    }
    "listeners" => {
      for (id, listener) in item
        .and_then(Item::as_table_like)
        .into_iter()
        .flat_map(|table| table.iter())
      {
        append(
          &mut fields,
          item,
          &[id],
          &[
            ("bind", "Bind address", Text),
            ("client_auth", "Client authentication", Text),
            ("allow_insecure_public", "Allow non-loopback plaintext", Boolean),
          ],
        );
        match listener.get("kind").and_then(Item::as_str) {
          Some("llm_api") => append(
            &mut fields,
            item,
            &[id, "cors"],
            &[
              ("enabled", "Enable CORS", Boolean),
              ("allow_localhost", "Allow localhost origins", Boolean),
            ],
          ),
          Some("forward_proxy") => append(
            &mut fields,
            item,
            &[id],
            &[
              ("ca_dir", "CA directory", Text),
              ("request_body_max_bytes", "Maximum request body bytes", Integer),
            ],
          ),
          _ => {}
        }
      }
    }
    "providers" => {
      for (id, _) in item
        .and_then(Item::as_table_like)
        .into_iter()
        .flat_map(|table| table.iter())
      {
        append(
          &mut fields,
          item,
          &[id],
          &[
            ("enable", "Enabled", Boolean),
            ("driver", "Driver", Text),
            ("base_url", "Base URL", Text),
            ("allow_insecure_http", "Allow non-loopback HTTP", Boolean),
          ],
        );
      }
    }
    _ => {}
  }
  fields
}

fn append(fields: &mut Vec<ConfigField>, section: Option<&Item>, prefix: &[&str], definitions: &[Definition]) {
  for &(relative, label, kind) in definitions {
    let mut path: Vec<_> = prefix.iter().copied().chain(relative.split('.')).collect();
    let mut item = get(section, &path);
    if relative == "usage_db_path" && item.is_none() {
      *path.last_mut().expect("field has a final key") = "db_path";
      item = get(section, &path);
      if item.is_none() {
        *path.last_mut().expect("field has a final key") = "usage_db_path";
      }
    }
    let value = match (kind, item) {
      (Boolean, Some(item)) => item.as_bool().map(|value| value.to_string()),
      (Integer, Some(item)) => item.as_integer().map(|value| value.to_string()),
      (Text, Some(item)) => item
        .as_str()
        .filter(|text| !super::protection::is_protected_text(text))
        .map(str::to_owned),
      (_, None) => None,
    };
    if item.is_none() || value.is_some() {
      fields.push(ConfigField {
        path: path.into_iter().map(str::to_owned).collect(),
        label: label.to_owned(),
        kind,
        value,
      });
    }
  }
}

fn get<'a>(item: Option<&'a Item>, path: &[&str]) -> Option<&'a Item> {
  path.iter().try_fold(item?, |item, key| item.as_table_like()?.get(key))
}
