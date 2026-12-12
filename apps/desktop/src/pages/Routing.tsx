import { useId, useState } from "react";
import { Code2, List } from "lucide-react";
import { ConfigurationPage } from "../components/configuration/ConfigurationPage";
import { TomlEditor } from "../components/configuration/TomlEditor";
import { ErrorMessage } from "../components/Feedback";
import {
  RoutingBrowser,
  isRoutingBrowseSection,
  type RoutingSelection,
} from "../components/routing/RoutingBrowser";
import { useConfigurationWorkspace } from "../lib/configuration";
import "./routing.css";

const section_details: Record<string, { label: string; description: string }> =
  {
    defaults: {
      label: "Defaults",
      description: "Choose the policy for the default API endpoint.",
    },
    profiles: {
      label: "Profiles",
      description: "Connect API paths and account selections to routes.",
    },
    routes: {
      label: "Routes",
      description: "Choose how requests reach providers and models.",
    },
    model_scores: {
      label: "Model scores",
      description: "Set provider preferences for exact model IDs and patterns.",
    },
    retry_policies: {
      label: "Retries",
      description: "Define shared retry policies for routes.",
    },
    bindings: {
      label: "Proxy bindings",
      description:
        "Route decoded proxy requests. The first matching rule wins.",
    },
    connect_rules: {
      label: "CONNECT rules",
      description: "Control how the forward proxy handles CONNECT requests.",
    },
    pool: {
      label: "Account pool",
      description: "Configure account rotation and session affinity.",
    },
    agents: {
      label: "Agent bindings",
      description: "Choose a routing profile for each agent.",
    },
    model_families: {
      label: "Model families",
      description: "Group interchangeable models used in legacy routing.",
    },
  };

const array_sections = new Set(["bindings", "connect_rules", "model_families"]);

function sectionLabel(section: string) {
  return array_sections.has(section) ? `[[${section}]]` : `[${section}]`;
}

export function Routing() {
  const { document, drafts, updateDraft, busy, loading } =
    useConfigurationWorkspace();
  const [selected_section, setSelectedSection] = useState("profiles");
  const [selection, setSelection] = useState<RoutingSelection>();
  const [queries, setQueries] = useState<Record<string, string>>({});
  const [source_section, setSourceSection] = useState<string>();
  const [editing, setEditing] = useState(false);
  const heading_id = useId();

  const sections = document?.sections.filter(
    (section) => section.area === "routing",
  );
  const section =
    sections?.find((item) => item.id === selected_section) ?? sections?.[0];
  const metadata = section && section_details[section.id];
  const overview = document?.overview;
  const browse_section =
    section && isRoutingBrowseSection(section.id) ? section.id : null;
  const can_browse = browse_section && overview;
  const show_editor = editing || !can_browse;
  const disabled = busy || loading;

  function selectSection(id: string, next_selection?: RoutingSelection) {
    setSelectedSection(id);
    setSelection(next_selection);
    if (next_selection) setQueries((previous) => ({ ...previous, [id]: "" }));
    setEditing(false);
    setSourceSection(undefined);
  }

  function editSection(id: string, source?: string) {
    setSelectedSection(id);
    setSourceSection(source);
    setEditing(true);
  }

  return (
    <ConfigurationPage title="Routing">
      {document && section && (
        <div className="routing-workspace">
          <nav className="routing-sections" aria-label="Routing sections">
            {sections?.map((item) => (
              <button
                key={item.id}
                type="button"
                aria-current={item.id === section.id ? "true" : undefined}
                onClick={() => selectSection(item.id)}
              >
                <span>{section_details[item.id]?.label ?? item.id}</span>
                {drafts[item.id] !== undefined &&
                  drafts[item.id] !== item.toml && <small>Draft</small>}
              </button>
            ))}
          </nav>

          <section className="routing-section" aria-labelledby={heading_id}>
            <header className="routing-section-heading">
              <div>
                <h2 id={heading_id}>{metadata?.label ?? section.id}</h2>
                {metadata && <p>{metadata.description}</p>}
              </div>
              {can_browse && (
                <button
                  type="button"
                  className="routing-view-button"
                  disabled={disabled}
                  onClick={() => {
                    if (show_editor) {
                      setEditing(false);
                      setSourceSection(undefined);
                    } else {
                      editSection(section.id);
                    }
                  }}
                >
                  {show_editor ? (
                    <List size={15} aria-hidden="true" />
                  ) : (
                    <Code2 size={15} aria-hidden="true" />
                  )}
                  {show_editor
                    ? "Browse saved policy"
                    : drafts[section.id] !== undefined &&
                        drafts[section.id] !== section.toml
                      ? "Open draft"
                      : "Edit TOML"}
                </button>
              )}
            </header>

            {browse_section && !overview && document.overview_error && (
              <ErrorMessage error={document.overview_error} />
            )}

            {show_editor ? (
              <div className="routing-source-editor">
                <div className="routing-source-context">
                  <code>
                    {source_section
                      ? `[${source_section}]`
                      : sectionLabel(section.id)}
                  </code>
                  {!section.present && (
                    <span>Absent from the saved configuration</span>
                  )}
                </div>
                {section.protected_paths.length > 0 && (
                  <p>Protected values are preserved when you save.</p>
                )}
                <TomlEditor
                  label={`${metadata?.label ?? section.id} TOML`}
                  value={drafts[section.id] ?? section.toml}
                  onChange={(value) => updateDraft(section.id, value)}
                  disabled={disabled}
                  focus_key={
                    editing ? (source_section ?? section.id) : undefined
                  }
                />
              </div>
            ) : (
              overview &&
              browse_section && (
                <RoutingBrowser
                  key={browse_section}
                  section={browse_section}
                  overview={overview}
                  schema={document.schema}
                  config_path={document.config_path}
                  disabled={disabled}
                  query={queries[browse_section] ?? ""}
                  onQueryChange={(value) =>
                    setQueries((previous) => ({
                      ...previous,
                      [browse_section]: value,
                    }))
                  }
                  selection={selection}
                  onSelect={setSelection}
                  onFollow={selectSection}
                  onEdit={editSection}
                />
              )
            )}

            {document.overlay_paths.length > 0 && (
              <details className="routing-fragments">
                <summary>Legacy configuration fragments</summary>
                <p>
                  Fragments can supply profiles, agent bindings, and model
                  scores.
                </p>
                <ul>
                  {document.overlay_paths.map((path) => (
                    <li key={path}>
                      <code>{path}</code>
                    </li>
                  ))}
                </ul>
              </details>
            )}
          </section>
        </div>
      )}
    </ConfigurationPage>
  );
}
