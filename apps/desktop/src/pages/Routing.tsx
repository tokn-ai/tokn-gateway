import { useEffect, useState } from "react";
import { Code2, GitFork, ListOrdered, Search, UsersRound } from "lucide-react";
import { ConfigurationPage } from "../components/configuration/ConfigurationPage";
import { TomlEditor } from "../components/configuration/TomlEditor";
import { Empty, ErrorMessage } from "../components/Feedback";
import { RoutingBrowser } from "../components/routing/RoutingBrowser";
import { ModelScores } from "../components/routing/ModelScores";
import type {
  RoutingFocus,
  RoutingSelection,
} from "../components/routing/routing-paths";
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

type Mode = "map" | "scores" | "source";

export function Routing({
  focus,
  onAccounts,
}: {
  focus?: RoutingFocus;
  onAccounts: () => void;
}) {
  const { document, drafts, updateDraft, busy, loading } =
    useConfigurationWorkspace();
  const [mode, setMode] = useState<Mode>("map");
  const [selection, setSelection] = useState<RoutingSelection>(focus ?? {});
  const [map_query, setMapQuery] = useState("");
  const [score_query, setScoreQuery] = useState("");
  const [selected_section, setSelectedSection] = useState("profiles");
  const [source_section, setSourceSection] = useState<string>();

  useEffect(() => {
    if (!focus) return;
    setSelection(focus);
    setMapQuery("");
    setMode("map");
  }, [focus]);

  const sections = document?.sections.filter(
    (section) => section.area === "routing",
  );
  const section =
    sections?.find((item) => item.id === selected_section) ?? sections?.[0];
  const metadata = section && section_details[section.id];
  const overview = document?.overview;
  const editing_route = source_section
    ? overview?.routes.find((route) => route.source.section === source_section)
    : undefined;
  const current = overview ? mode : "source";
  const disabled = busy || loading;
  const routing_dirty = sections?.some(({ id }) => drafts[id] !== undefined);
  const scores = current === "scores";
  const setQuery = scores ? setScoreQuery : setMapQuery;

  function editSection(id: string, source?: string) {
    setSelectedSection(id);
    setSourceSection(source);
    setMode("source");
  }

  return (
    <ConfigurationPage title="Routing">
      {document && section && sections ? (
        <>
          <nav className="routing-toolbar" aria-label="Routing tools">
            <div className="routing-modes">
              <button
                type="button"
                disabled={!overview}
                aria-pressed={current === "map"}
                onClick={() => setMode("map")}
              >
                <GitFork size={15} aria-hidden="true" /> Saved map
              </button>
              <button
                type="button"
                disabled={!overview}
                aria-pressed={scores}
                onClick={() => setMode("scores")}
              >
                <ListOrdered size={15} aria-hidden="true" /> Model scores
              </button>
              <button
                type="button"
                aria-pressed={current === "source"}
                onClick={() =>
                  scores ? editSection("model_scores") : setMode("source")
                }
              >
                <Code2 size={15} aria-hidden="true" /> Edit TOML
                {routing_dirty && (
                  <span className="configuration-unsaved">
                    <span className="sr-only">, unsaved changes</span>
                  </span>
                )}
              </button>
            </div>
            {current !== "source" && (
              <label className="routing-search">
                <Search size={14} aria-hidden="true" />
                <input
                  type="search"
                  value={scores ? score_query : map_query}
                  aria-label={
                    scores ? "Search model scores" : "Search saved paths"
                  }
                  placeholder={
                    scores
                      ? "Model, provider, score…"
                      : "Profile, route, account…"
                  }
                  onChange={(event) => setQuery(event.target.value)}
                />
              </label>
            )}
            <button type="button" onClick={onAccounts}>
              <UsersRound size={15} aria-hidden="true" /> Manage accounts
            </button>
          </nav>

          {!overview && (
            <ErrorMessage
              error={
                document.overview_error ??
                "Saved routing paths are unavailable."
              }
            />
          )}

          {current === "map" && overview && (
            <RoutingBrowser
              overview={overview}
              query={map_query}
              config_path={document.config_path}
              legacy={document.schema === "legacy"}
              disabled={disabled}
              selection={selection}
              onSelect={setSelection}
              onEdit={editSection}
              onAccounts={onAccounts}
              onClear={() => setMapQuery("")}
            />
          )}
          {current === "scores" && overview && (
            <ModelScores
              rules={overview.model_scores}
              query={score_query}
              config_path={document.config_path}
              disabled={disabled}
              onEdit={editSection}
              onClear={() => setScoreQuery("")}
            />
          )}
          {current === "source" && (
            <div className="routing-editor">
              <nav aria-label="Routing sections">
                {sections.map(({ id }) => (
                  <button
                    key={id}
                    type="button"
                    aria-current={section.id === id ? "true" : undefined}
                    disabled={disabled}
                    onClick={() => editSection(id)}
                  >
                    {section_details[id]?.label ?? id}
                    {drafts[id] !== undefined && (
                      <span className="configuration-unsaved">
                        <span className="sr-only">, unsaved changes</span>
                      </span>
                    )}
                  </button>
                ))}
              </nav>
              <section className="routing-source-editor">
                <header className="routing-section-heading">
                  <h2>{metadata?.label ?? section.id}</h2>
                  {metadata && <p>{metadata.description}</p>}
                </header>
                <div className="routing-source-context">
                  <code>
                    {source_section
                      ? `[${source_section}]`
                      : sectionLabel(section.id)}
                  </code>
                  {!section.present && (
                    <span>Absent from the saved configuration</span>
                  )}
                  {editing_route && editing_route.used_by.length > 1 && (
                    <span className="routing-shared-notice">
                      Shared by {editing_route.used_by.join(", ")}
                    </span>
                  )}
                </div>
                {section.protected_paths.length > 0 && (
                  <p>Protected values are preserved when you save.</p>
                )}
                <TomlEditor
                  key={section.id}
                  label={`${metadata?.label ?? section.id} TOML`}
                  value={drafts[section.id] ?? section.toml}
                  onChange={(value) => updateDraft(section.id, value)}
                  disabled={disabled}
                  focus_key={source_section ?? section.id}
                />
              </section>
            </div>
          )}
        </>
      ) : (
        <Empty>No routing sections are available.</Empty>
      )}
    </ConfigurationPage>
  );
}
