import { useEffect, useId, useState } from "react";
import {
  Cable,
  Code2,
  Network,
  Server,
  Settings2,
  ShieldCheck,
  SlidersHorizontal,
} from "lucide-react";
import {
  ConfigurationPage,
  ConfigurationSections,
} from "../components/configuration/ConfigurationPage";
import { TomlEditor } from "../components/configuration/TomlEditor";
import { Empty, ErrorMessage } from "../components/Feedback";
import { useConfigurationWorkspace } from "../lib/configuration";
import { api } from "../lib/tauri";
import type { ConfigField, ConfigSection } from "../lib/types";
import "./configuration.css";

const section_details: Record<
  string,
  { title: string; description: string; icon: typeof Settings2 }
> = {
  listeners: {
    title: "Listeners",
    description: "API and forward proxy addresses, ports, and authentication.",
    icon: Network,
  },
  providers: {
    title: "Providers",
    description: "Upstream drivers and connection settings.",
    icon: Server,
  },
  service: {
    title: "Service",
    description: "Logging, outbound connections, history, and model refresh.",
    icon: Settings2,
  },
  server: {
    title: "API server",
    description: "The API address, port, and client access settings.",
    icon: Network,
  },
  proxy: {
    title: "Outbound proxy",
    description: "Proxy settings for connections to upstream providers.",
    icon: Cable,
  },
  proxy_mode: {
    title: "Forward proxy",
    description: "The listener and connection policy for proxy clients.",
    icon: Cable,
  },
  api_key: {
    title: "Client authentication",
    description: "API key requirements for clients of this gateway.",
    icon: ShieldCheck,
  },
  logging: {
    title: "Logging",
    description: "Log levels, output format, and destination.",
    icon: Settings2,
  },
  usage: {
    title: "Usage storage",
    description: "Files and capture settings for request history.",
    icon: Server,
  },
  db: {
    title: "Database",
    description: "Files and capture settings for request history.",
    icon: Server,
  },
};

function label(key: string) {
  if (key === "cors") return "CORS";
  const words = key.replaceAll("_", " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

function details(id: string) {
  return (
    section_details[id] ?? {
      title: label(id),
      description: "",
      icon: Settings2,
    }
  );
}

type Inspection = {
  toml: string;
  section?: ConfigSection;
  error?: string;
};

type FieldInput = { key: string; value: string };

export function Configuration() {
  const workspace = useConfigurationWorkspace();
  const [selected_id, setSelectedId] = useState("");
  const sections = workspace.document?.sections.filter(
    (section) => section.area === "configuration",
  );
  const selected =
    sections?.find((section) => section.id === selected_id) ?? sections?.[0];

  return (
    <ConfigurationPage title="Configuration">
      {selected && sections ? (
        <>
          <ConfigurationSections
            title="Configuration"
            sections={sections}
            selected={selected.id}
            describe={details}
            onSelect={setSelectedId}
          />

          <SectionEditor
            key={selected.id}
            section={selected}
            toml={workspace.drafts[selected.id] ?? selected.toml}
            workspace={workspace}
          />
        </>
      ) : (
        <Empty>No configuration sections are available.</Empty>
      )}
    </ConfigurationPage>
  );
}

function SectionEditor({
  section,
  toml,
  workspace,
}: {
  section: ConfigSection;
  toml: string;
  workspace: ReturnType<typeof useConfigurationWorkspace>;
}) {
  const heading_id = useId();
  const [mode, setMode] = useState<"settings" | "toml">(
    section.fields.length ? "settings" : "toml",
  );
  const [selected_group, setSelectedGroup] = useState("");
  const [field_input, setFieldInput] = useState<FieldInput>();
  const [inspection, setInspection] = useState<Inspection>();
  const [field_error, setFieldError] = useState<{
    toml: string;
    error: string;
  }>();
  const { title, description, icon: Icon } = details(section.id);
  const current = inspection?.toml === toml ? inspection : undefined;
  const fields =
    toml === section.toml ? section.fields : current?.section?.fields;
  const needs_inspection =
    mode === "settings" && toml !== section.toml && !current;
  const { setFieldPending } = workspace;

  useEffect(() => () => setFieldPending(false), [setFieldPending]);

  useEffect(() => {
    setFieldError(undefined);
  }, [workspace.document]);

  useEffect(() => {
    if (!needs_inspection) return;
    let active = true;
    void api.inspectConfigurationSection(section.id, toml).then(
      (view) => {
        if (active) setInspection({ toml, section: view });
      },
      (error: unknown) => {
        if (active) setInspection({ toml, error: String(error) });
      },
    );
    return () => {
      active = false;
    };
  }, [needs_inspection, section.id, toml]);

  function changeMode(next: "settings" | "toml") {
    setMode(next);
    setFieldError(undefined);
  }

  function updateFieldInput(field: ConfigField, value: string) {
    const pending = value !== (field.value ?? "");
    setFieldInput(
      pending ? { key: JSON.stringify(field.path), value } : undefined,
    );
    setFieldPending(pending);
    setFieldError(undefined);
  }

  function clearFieldInput() {
    setFieldInput(undefined);
    setFieldPending(false);
    setFieldError(undefined);
  }

  async function editField(field: ConfigField, input: string) {
    const release = workspace.beginDraftEdit();
    if (!release) return;
    setFieldError(undefined);
    try {
      const value = field.kind === "integer" ? input.trim() : input;
      if (field.kind === "integer" && value && !/^[+-]?\d+$/.test(value)) {
        setFieldError({
          toml,
          error: "Enter a whole number for this setting.",
        });
        return;
      }
      const scalar =
        field.kind === "text" && value !== "" ? JSON.stringify(value) : value;
      const updated = await api.editConfigurationField(
        section.id,
        toml,
        field.path,
        scalar,
      );
      setInspection({ toml: updated.toml, section: updated });
      workspace.updateDraft(section.id, updated.toml);
      clearFieldInput();
    } catch (error) {
      setFieldError({ toml, error: String(error) });
    } finally {
      release();
    }
  }

  return (
    <section className="configuration-section" aria-labelledby={heading_id}>
      <header className="configuration-section-header">
        <div className="configuration-section-heading">
          <span className="configuration-section-icon">
            <Icon size={20} aria-hidden="true" />
          </span>
          <div>
            <h2 id={heading_id}>{title}</h2>
            {description && <p>{description}</p>}
          </div>
        </div>
        <div
          className="configuration-view"
          role="group"
          aria-label={`${title} editor`}
        >
          <button
            type="button"
            aria-pressed={mode === "settings"}
            disabled={workspace.busy || workspace.field_pending}
            onClick={() => changeMode("settings")}
          >
            <SlidersHorizontal size={14} aria-hidden="true" /> Common settings
          </button>
          <button
            type="button"
            aria-pressed={mode === "toml"}
            disabled={workspace.busy || workspace.field_pending}
            onClick={() => changeMode("toml")}
          >
            <Code2 size={14} aria-hidden="true" /> TOML
          </button>
        </div>
      </header>

      {section.protected_paths.length > 0 && (
        <p className="configuration-protected">
          <ShieldCheck size={16} aria-hidden="true" />
          Protected credentials stay in the config file. Use a local editor to
          change them.
        </p>
      )}

      {mode === "toml" ? (
        <TomlEditor
          label={`${title} configuration in TOML`}
          value={toml}
          disabled={workspace.busy}
          onChange={(value) => workspace.updateDraft(section.id, value)}
        />
      ) : (
        <div className="configuration-settings">
          <ErrorMessage
            error={field_error?.toml === toml ? field_error.error : ""}
          />
          {current?.error && toml !== section.toml ? (
            <div className="configuration-section-message">
              <ErrorMessage error={current.error} />
              <button type="button" onClick={() => changeMode("toml")}>
                Return to TOML
              </button>
            </div>
          ) : needs_inspection ? (
            <p className="configuration-section-message" role="status">
              Reading draft…
            </p>
          ) : fields?.length ? (
            <Fields
              section_id={section.id}
              fields={fields}
              saved_fields={section.fields}
              selected_group={selected_group}
              onSelectGroup={(group) => {
                setSelectedGroup(group);
                setFieldError(undefined);
              }}
              disabled={workspace.busy}
              input={field_input}
              onInput={updateFieldInput}
              onEdit={editField}
              onCancel={clearFieldInput}
            />
          ) : (
            <div className="configuration-section-message">
              <p>Edit this section in TOML.</p>
              <button type="button" onClick={() => changeMode("toml")}>
                Open TOML
              </button>
            </div>
          )}
        </div>
      )}
    </section>
  );
}

function Fields({
  section_id,
  fields,
  saved_fields,
  selected_group,
  onSelectGroup,
  disabled,
  input,
  onInput,
  onEdit,
  onCancel,
}: {
  section_id: string;
  fields: ConfigField[];
  saved_fields: ConfigField[];
  selected_group: string;
  onSelectGroup: (group: string) => void;
  disabled: boolean;
  input?: FieldInput;
  onInput: (field: ConfigField, value: string) => void;
  onEdit: (field: ConfigField, value: string) => void;
  onCancel: () => void;
}) {
  const fieldset_id = useId();
  const saved = new Map(
    saved_fields.map((field) => [JSON.stringify(field.path), field]),
  );
  const groups = new Map<string, { name: string; fields: ConfigField[] }>();
  for (const field of fields) {
    const path = field.path.slice(0, -1);
    const key = JSON.stringify(path);
    const group = groups.get(key) ?? {
      name: path
        .map((part, index) =>
          index === 0 &&
          (section_id === "providers" || section_id === "listeners")
            ? part
            : label(part),
        )
        .join(" / "),
      fields: [],
    };
    group.fields.push(field);
    groups.set(key, group);
  }

  const options = Array.from(groups);
  const selected =
    options.find(([key]) => key === selected_group) ?? options[0];
  if (!selected) return null;
  const [selected_key, group] = selected;
  const multiple_groups = options.length > 1;

  return (
    <div
      className={
        multiple_groups ? "configuration-form grouped" : "configuration-form"
      }
    >
      {multiple_groups && (
        <div
          className="configuration-field-groups"
          role="group"
          aria-label="Common settings groups"
        >
          {options.map(([key, option]) => (
            <button
              key={key}
              type="button"
              aria-pressed={key === selected_key}
              aria-controls={fieldset_id}
              disabled={disabled || !!input}
              onClick={() => onSelectGroup(key)}
            >
              <span>{option.name || "General"}</span>
              <span className="configuration-group-size" aria-hidden="true">
                {option.fields.length}
              </span>
            </button>
          ))}
        </div>
      )}
      <fieldset
        id={fieldset_id}
        className="configuration-field-group"
        disabled={disabled}
      >
        {(group.name || multiple_groups) && (
          <legend className="sr-only">{group.name || "General"}</legend>
        )}
        {group.name && (
          <h3 className="configuration-group-title">{group.name}</h3>
        )}
        {group.fields.map((field) => {
          const key = JSON.stringify(field.path);
          const active = input?.key === key;
          return (
            <Field
              key={key}
              saved={saved.get(key)}
              field={field}
              client_auth={
                section_id === "listeners" &&
                field.path.length === 2 &&
                field.path[1] === "client_auth"
              }
              disabled={!!input && !active}
              input={active ? input.value : undefined}
              onInput={onInput}
              onEdit={onEdit}
              onCancel={onCancel}
            />
          );
        })}
      </fieldset>
    </div>
  );
}

const authentication_options = [
  ["none", "None"],
  ["local_keys", "Local API keys"],
];

const boolean_options = [
  ["", "Default"],
  ["true", "Enabled"],
  ["false", "Disabled"],
];

function Field({
  field,
  saved,
  client_auth,
  disabled,
  input,
  onInput,
  onEdit,
  onCancel,
}: {
  field: ConfigField;
  saved?: ConfigField;
  client_auth: boolean;
  disabled: boolean;
  input?: string;
  onInput: (field: ConfigField, value: string) => void;
  onEdit: (field: ConfigField, value: string) => void;
  onCancel: () => void;
}) {
  const id = useId();
  const value = field.value ?? "";
  const options = client_auth
    ? authentication_options
    : field.kind === "boolean"
      ? boolean_options
      : null;
  const saved_label =
    options?.find(([option]) => option === (saved?.value ?? ""))?.[1] ??
    saved?.value ??
    "Unset";
  const changed = saved && saved.value !== field.value;
  const commit = (next: string) => {
    if (next !== value) onEdit(field, next);
  };

  return (
    <div className="configuration-field">
      <div className="configuration-field-label">
        <label htmlFor={id}>{field.label}</label>
        {changed && (
          <small id={id + "-saved"}>Saved value · {saved_label}</small>
        )}
      </div>
      {options ? (
        <select
          id={id}
          aria-describedby={changed ? id + "-saved" : undefined}
          disabled={disabled}
          required={client_auth}
          value={options.some(([option]) => option === value) ? value : ""}
          onChange={(event) => commit(event.target.value)}
        >
          {client_auth && (
            <option value="" disabled>
              {value ? "Invalid mode" : "Choose authentication"}
            </option>
          )}
          {options.map(([option, title]) => (
            <option key={option} value={option}>
              {title}
            </option>
          ))}
        </select>
      ) : (
        <div className="configuration-field-control">
          <input
            id={id}
            aria-describedby={changed ? id + "-saved" : undefined}
            type="text"
            inputMode={field.kind === "integer" ? "numeric" : "text"}
            disabled={disabled}
            spellCheck={false}
            placeholder="Unset"
            value={input ?? value}
            onChange={(event) => onInput(field, event.target.value)}
            onKeyDown={(event) => {
              if (input === undefined || event.nativeEvent.isComposing) return;
              if (event.key === "Enter") {
                event.preventDefault();
                commit(input);
              } else if (event.key === "Escape") {
                event.preventDefault();
                onCancel();
              }
            }}
          />
          {input !== undefined && (
            <div className="configuration-field-actions">
              <button type="button" onClick={onCancel}>
                Cancel
              </button>
              <button
                type="button"
                className="primary"
                onClick={() => commit(input)}
              >
                Update draft
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
