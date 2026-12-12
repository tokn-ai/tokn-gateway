import { useEffect, useId, useRef } from "react";
import { ArrowRight, ChevronRight, Code2, Search } from "lucide-react";
import type {
  RoutingOverview,
  RoutingProfileSummary,
  RoutingRouteSummary,
  RoutingSource,
  RoutingSummaryField,
} from "../../lib/types";
import "./RoutingBrowser.css";

type BrowseSection = "defaults" | "profiles" | "routes" | "model_scores";
type ModelScoreRule = RoutingOverview["model_scores"][number];

export interface RoutingSelection {
  key: string;
  focus_detail?: boolean;
}

type Entry =
  | { kind: "profile"; key: string; profile: RoutingProfileSummary }
  | { kind: "route"; key: string; route: RoutingRouteSummary }
  | { kind: "model_score"; key: string; rule: ModelScoreRule };

interface RoutingBrowserProps {
  section: BrowseSection;
  overview: RoutingOverview;
  schema: string;
  config_path: string;
  disabled: boolean;
  query: string;
  onQueryChange: (query: string) => void;
  selection?: RoutingSelection;
  onSelect: (selection: RoutingSelection) => void;
  onFollow: (
    section: "profiles" | "routes",
    selection: RoutingSelection,
  ) => void;
  onEdit: (section: BrowseSection, source?: string) => void;
}

const section_names: Record<BrowseSection, string> = {
  defaults: "defaults",
  profiles: "profiles",
  routes: "routes",
  model_scores: "model scores",
};

export function isRoutingBrowseSection(
  section: string,
): section is BrowseSection {
  return Object.prototype.hasOwnProperty.call(section_names, section);
}

function entryKey(
  kind: "profile" | "route",
  item: { id: string; source: RoutingSource },
) {
  return JSON.stringify([kind, item.id, item.source.path, item.source.section]);
}

function profileEntry(profile: RoutingProfileSummary): Entry {
  return { kind: "profile", key: entryKey("profile", profile), profile };
}

function routeEntry(route: RoutingRouteSummary): Entry {
  return { kind: "route", key: entryKey("route", route), route };
}

function entriesFor(
  section: BrowseSection,
  overview: RoutingOverview,
): Entry[] {
  switch (section) {
    case "defaults":
      return [
        ...overview.profiles
          .filter(({ source }) => source.section === "defaults")
          .map(profileEntry),
        ...overview.routes
          .filter(({ source }) => source.section === "defaults")
          .map(routeEntry),
      ];
    case "profiles":
      return overview.profiles.map(profileEntry);
    case "routes":
      return overview.routes.map(routeEntry);
    case "model_scores":
      return overview.model_scores.map((rule) => ({
        kind: "model_score",
        key: `model_score:${rule.pattern}`,
        rule,
      }));
  }
}

function fileName(path: string) {
  return path.split(/[\\/]/).at(-1) || path;
}

function displayKind(kind: string) {
  return kind.replaceAll("_", " ");
}

function entryTitle(entry: Entry, section: BrowseSection) {
  switch (entry.kind) {
    case "profile":
      return section === "defaults" ? "Default profile" : entry.profile.id;
    case "route":
      return section === "defaults" ? "Default route" : entry.route.id;
    case "model_score":
      return entry.rule.pattern;
  }
}

function entrySubtitle(entry: Entry, config_path: string) {
  if (entry.kind === "model_score") {
    const providers = entry.rule.scores.map(({ provider }) => provider);
    return providers.length ? providers.join(", ") : "No provider scores";
  }
  const item = entry.kind === "profile" ? entry.profile : entry.route;
  if (item.source.path !== config_path)
    return `Fragment · ${fileName(item.source.path)}`;
  if (item.source.generated) return "From defaults";
  return entry.kind === "profile"
    ? (entry.profile.api_path ?? "No API path")
    : entry.route.target;
}

function searchValues(
  entry: Entry,
  section: BrowseSection,
  config_path: string,
) {
  const common = [
    entryTitle(entry, section),
    entrySubtitle(entry, config_path),
  ];
  if (entry.kind === "model_score") {
    return [
      ...common,
      entry.rule.section,
      ...entry.rule.scores.flatMap(({ provider, score, source }) => [
        provider,
        score,
        source.path,
      ]),
    ];
  }

  const item = entry.kind === "profile" ? entry.profile : entry.route;
  const links =
    entry.kind === "profile"
      ? [
          entry.profile.route_id,
          entry.profile.route_kind,
          entry.profile.api_path,
        ]
      : [entry.route.kind, entry.route.target, ...entry.route.used_by];
  return [
    ...common,
    item.source.section,
    item.source.path,
    ...links,
    ...item.fields.flatMap(({ label, value }) => [label, value]),
  ];
}

export function RoutingBrowser({
  section,
  overview,
  schema,
  config_path,
  disabled,
  query,
  onQueryChange,
  selection,
  onSelect,
  onFollow,
  onEdit,
}: RoutingBrowserProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  const detail_id = useId();
  const section_name = section_names[section];
  const search = query.trim().toLowerCase();
  const entries = entriesFor(section, overview);
  const visible = search
    ? entries.filter((entry) =>
        searchValues(entry, section, config_path)
          .join(" ")
          .toLowerCase()
          .includes(search),
      )
    : entries;
  const current =
    visible.find(({ key }) => key === selection?.key) ?? visible[0];

  useEffect(() => {
    if (selection?.focus_detail && selection.key === current?.key) {
      heading.current?.focus();
    }
  }, [selection, current?.key]);

  return (
    <div className="routing-browser">
      {entries.length > 0 && section !== "defaults" && (
        <div className="routing-browser-toolbar">
          <label className="routing-browser-search">
            <Search size={15} aria-hidden="true" />
            <input
              type="search"
              aria-label={`Search ${section_name}`}
              placeholder={`Search ${section_name}…`}
              value={query}
              onChange={(event) => onQueryChange(event.target.value)}
            />
          </label>
          <span className="routing-result-count" role="status">
            {visible.length === entries.length
              ? entries.length
              : `${visible.length} of ${entries.length}`}{" "}
            {entries.length === 1 ? section_name.slice(0, -1) : section_name}
          </span>
        </div>
      )}
      {current ? (
        <div className="routing-browser-split">
          <ul
            className="routing-browser-rows"
            aria-label={`Saved ${section_name}`}
          >
            {visible.map((entry) => (
              <li key={entry.key}>
                <button
                  type="button"
                  className="routing-browser-row"
                  aria-pressed={current.key === entry.key}
                  onClick={() => onSelect({ key: entry.key })}
                >
                  <span>
                    <strong>{entryTitle(entry, section)}</strong>
                    <small>{entrySubtitle(entry, config_path)}</small>
                  </span>
                  <ChevronRight size={15} aria-hidden="true" />
                </button>
              </li>
            ))}
          </ul>
          <section
            className="routing-browser-detail"
            aria-labelledby={detail_id}
          >
            <h3 ref={heading} id={detail_id} tabIndex={-1}>
              {entryTitle(current, section)}
            </h3>
            {current.kind === "model_score" ? (
              <ModelScoreDetails
                rule={current.rule}
                config_path={config_path}
                disabled={disabled}
                onEdit={onEdit}
              />
            ) : (
              <PolicyDetails
                entry={current}
                overview={overview}
                is_v2={schema === "v2"}
                config_path={config_path}
                disabled={disabled}
                onEdit={onEdit}
                onFollow={onFollow}
              />
            )}
          </section>
        </div>
      ) : (
        <div className="routing-browser-empty">
          <h3>
            {search
              ? `No ${section_name} match`
              : `No ${section_name} configured`}
          </h3>
          <button
            type="button"
            disabled={disabled && !search}
            onClick={() => (search ? onQueryChange("") : onEdit(section))}
          >
            {search ? "Clear search" : "Edit TOML"}
          </button>
        </div>
      )}
    </div>
  );
}

function SummaryFields({ fields }: { fields: RoutingSummaryField[] }) {
  return (
    <dl className="routing-browser-facts">
      {fields.map(({ label, value }) => (
        <div key={label}>
          <dt>{label}</dt>
          <dd>{value || "Not specified"}</dd>
        </div>
      ))}
    </dl>
  );
}

function PolicyDetails({
  entry,
  overview,
  is_v2,
  config_path,
  disabled,
  onEdit,
  onFollow,
}: {
  entry: Exclude<Entry, { kind: "model_score" }>;
  overview: RoutingOverview;
  is_v2: boolean;
  config_path: string;
  disabled: boolean;
  onEdit: RoutingBrowserProps["onEdit"];
  onFollow: RoutingBrowserProps["onFollow"];
}) {
  const profile = entry.kind === "profile" ? entry.profile : null;
  const route = entry.kind === "route" ? entry.route : null;
  const linked_route = profile?.route_id
    ? overview.routes.find(({ id }) => id === profile.route_id)
    : undefined;
  const item = entry.kind === "profile" ? entry.profile : entry.route;
  const source = item.source;
  const source_section =
    source.section === "defaults"
      ? "defaults"
      : entry.kind === "profile"
        ? "profiles"
        : "routes";
  const fields = route
    ? [
        { label: "Route type", value: displayKind(route.kind) },
        { label: "Target", value: route.target },
        ...route.fields,
      ]
    : item.fields;

  return (
    <>
      {profile && (
        <dl className="routing-browser-facts">
          <div>
            <dt>{is_v2 ? "Route" : "Routing mode"}</dt>
            <dd>
              {linked_route ? (
                <button
                  type="button"
                  className="routing-browser-reference"
                  onClick={() =>
                    onFollow("routes", {
                      key: entryKey("route", linked_route),
                      focus_detail: true,
                    })
                  }
                >
                  {linked_route.id} <ArrowRight size={13} aria-hidden="true" />
                </button>
              ) : (
                profile.route_id || displayKind(profile.route_kind)
              )}
            </dd>
          </div>
          <div>
            <dt>API path</dt>
            <dd>
              {profile.api_path ? (
                <code>{profile.api_path}</code>
              ) : (
                "No API path"
              )}
            </dd>
          </div>
        </dl>
      )}
      <SummaryFields fields={fields} />
      {route && (
        <div className="routing-browser-links">
          <h4>Used by profiles</h4>
          {route.used_by.length > 0 ? (
            <ul>
              {route.used_by.map((id) => {
                const target = overview.profiles.find((item) => item.id === id);
                return (
                  <li key={id}>
                    {target ? (
                      <button
                        type="button"
                        className="routing-browser-reference"
                        onClick={() =>
                          onFollow("profiles", {
                            key: entryKey("profile", target),
                            focus_detail: true,
                          })
                        }
                      >
                        {id} <ArrowRight size={13} aria-hidden="true" />
                      </button>
                    ) : (
                      id
                    )}
                  </li>
                );
              })}
            </ul>
          ) : (
            <p>No saved profiles use this route.</p>
          )}
        </div>
      )}
      <div className="routing-browser-source">
        <div>
          <h4>Configuration source</h4>
          <code>{`[${source.section}]`}</code>
          <small title={source.path}>{source.path}</small>
        </div>
        {source.path === config_path ? (
          <button
            type="button"
            disabled={disabled}
            onClick={() => onEdit(source_section, source.section)}
          >
            <Code2 size={14} aria-hidden="true" /> Edit source
          </button>
        ) : (
          <small>Read-only fragment</small>
        )}
      </div>
    </>
  );
}

function ModelScoreDetails({
  rule,
  config_path,
  disabled,
  onEdit,
}: {
  rule: ModelScoreRule;
  config_path: string;
  disabled: boolean;
  onEdit: RoutingBrowserProps["onEdit"];
}) {
  const has_primary_score = rule.scores.some(
    ({ source }) => source.path === config_path,
  );
  return (
    <>
      {rule.scores.length ? (
        <table className="routing-score-table">
          <caption className="sr-only">
            Provider scores for {rule.pattern}
          </caption>
          <thead>
            <tr>
              <th scope="col">Provider</th>
              <th scope="col">Score</th>
              <th scope="col">Source file</th>
            </tr>
          </thead>
          <tbody>
            {rule.scores.map(({ provider, score, source }) => (
              <tr key={provider}>
                <th scope="row">{provider}</th>
                <td>{score}</td>
                <td title={source.path}>
                  {fileName(source.path)}
                  {source.path !== config_path && (
                    <small>Read-only fragment</small>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        <p>No provider scores are defined for this pattern.</p>
      )}
      <div className="routing-browser-source">
        <div>
          <h4>Configuration table</h4>
          <code>{`[${rule.section}]`}</code>
        </div>
        {(has_primary_score || !rule.scores.length) && (
          <button
            type="button"
            disabled={disabled}
            onClick={() => onEdit("model_scores", rule.section)}
          >
            <Code2 size={14} aria-hidden="true" /> Edit source
          </button>
        )}
      </div>
    </>
  );
}
