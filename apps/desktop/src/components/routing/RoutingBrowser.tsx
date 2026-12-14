import { useEffect, useRef, useState } from "react";
import {
  Check,
  Code2,
  Copy,
  Layers,
  Route,
  Server,
  UsersRound,
  type LucideIcon,
} from "lucide-react";
import { useGateway } from "../../lib/gateway";
import type {
  RoutingOverview,
  RoutingProfileSummary,
  RoutingSource,
} from "../../lib/types";
import {
  routingGroups,
  selectedPath,
  selectionFor,
  type RoutingPath,
  type RoutingSelection,
} from "./routing-paths";
import "./RoutingBrowser.css";

interface RoutingBrowserProps {
  overview: RoutingOverview;
  query: string;
  config_path: string;
  legacy: boolean;
  disabled: boolean;
  selection: RoutingSelection;
  onSelect: (selection: RoutingSelection) => void;
  onEdit: (section: string, source?: string) => void;
  onAccounts: () => void;
  onClear: () => void;
}

export function RoutingBrowser({
  overview,
  query,
  config_path,
  legacy,
  disabled,
  selection,
  onSelect,
  onEdit,
  onAccounts,
  onClear,
}: RoutingBrowserProps) {
  const groups = routingGroups(overview, query);
  const paths = groups.flatMap((group) => group.paths);
  const selected = selectedPath(paths, selection);
  const current = selected ?? (query.trim() ? paths[0] : undefined);
  const route_focus = selected && selection.route_id && !selection.profile_id;
  const tab =
    (selected && selection.node) ??
    (route_focus || !current?.profile ? "route" : "profile");
  const map = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const node = map.current?.querySelector<HTMLButtonElement>(
      '[aria-pressed="true"]',
    );
    node?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [selection, current?.key]);

  if (!paths.length) {
    return (
      <div className="empty">
        <h3>
          {query.trim()
            ? "No paths match this search"
            : "No saved routing paths"}
        </h3>
        <button
          type="button"
          disabled={disabled}
          onClick={() => (query.trim() ? onClear() : onEdit("profiles"))}
        >
          {query.trim() ? "Clear search" : "Edit profiles"}
        </button>
      </div>
    );
  }

  return (
    <section className="routing-browser" aria-label="Saved routing paths">
      <div className="route-map" ref={map}>
        <div className="route-map-columns">
          <span>Profile</span>
          <span>{legacy ? "Routing mode" : "Route"}</span>
          <span>{legacy ? "Default provider" : "Target"} &amp; accounts</span>
        </div>
        <div className="route-map-paths">
          {groups.map(({ key, paths }) => {
            const active_index = paths.findIndex((path) => path === current);
            const active = active_index >= 0;
            const whole_route = active && tab === "route";
            const leader = paths[active ? active_index : 0];
            const { route, profile } = leader;
            const kind = (route?.kind ?? profile?.route_kind ?? "").replaceAll(
              "_",
              " ",
            );
            const shared = (route?.used_by.length ?? 0) > 1;
            const title = route?.id ?? profile?.route_id ?? kind;
            return (
              <div className="route-map-group" key={key}>
                <div className="route-map-stack">
                  {paths.map((path) =>
                    path.profile ? (
                      <MapNode
                        key={path.key}
                        title={path.profile.id}
                        subtitle={path.profile.api_path ?? "No API path"}
                        icon={Layers}
                        role="Profile"
                        linked={whole_route || path === current}
                        selected={path === current && tab === "profile"}
                        onClick={() => onSelect(selectionFor(path, "profile"))}
                      />
                    ) : (
                      <span className="route-map-unused" key={path.key}>
                        No profile
                      </span>
                    ),
                  )}
                </div>
                {profile ? (
                  <Connections
                    count={paths.length}
                    index={active_index}
                    all={whole_route}
                  />
                ) : (
                  <span />
                )}
                <MapNode
                  title={title}
                  subtitle={
                    legacy ? "Legacy mode" : shared ? kind + " · Shared" : kind
                  }
                  role={legacy ? "Routing mode" : "Route"}
                  selected={whole_route}
                  linked={active}
                  icon={Route}
                  onClick={() => onSelect(selectionFor(leader, "route"))}
                />
                <Connections
                  count={paths.length}
                  index={active_index}
                  all={whole_route}
                  reverse
                />
                <div className="route-map-stack">
                  {paths.map((path) => (
                    <MapNode
                      key={path.key}
                      title={path.target}
                      subtitle={
                        path.accounts ??
                        (path.profile ? "Account unspecified" : "Unassigned")
                      }
                      icon={Server}
                      role="Target"
                      linked={whole_route || path === current}
                      selected={path === current && tab === "target"}
                      onClick={() => onSelect(selectionFor(path, "target"))}
                    />
                  ))}
                </div>
              </div>
            );
          })}
        </div>
      </div>
      {current ? (
        <PathInspector
          key={current.key + tab}
          path={current}
          tab={tab}
          legacy={legacy}
          config_path={config_path}
          disabled={disabled}
          onEdit={onEdit}
          onAccounts={onAccounts}
          onSelect={(next) => {
            // A shared route can reference profiles hidden by the search.
            if (!selectedPath(paths, next)) onClear();
            onSelect(next);
          }}
        />
      ) : (
        <aside className="route-inspector">
          <h3>Choose a saved path</h3>
          <p>
            There is no unique match for this selection in the saved
            configuration.
          </p>
        </aside>
      )}
    </section>
  );
}

function Connections({
  count,
  index,
  all,
  reverse,
}: {
  count: number;
  index: number;
  all: boolean;
  reverse?: boolean;
}) {
  // Both outer stacks use equal-height rows. Their midpoint coordinates
  // stay aligned with the branch tips regardless of the window size.
  return (
    <svg
      className="route-map-wires"
      viewBox="0 0 100 100"
      preserveAspectRatio="none"
      aria-hidden="true"
    >
      <g transform={reverse ? "translate(100 0) scale(-1 1)" : undefined}>
        {Array.from({ length: count }, (_, i) => {
          const y = (100 * (i + 0.5)) / count;
          return (
            <path
              key={i}
              className={all || index === i ? "selected" : undefined}
              d={`M0 ${y} C55 ${y} 45 50 100 50`}
              vectorEffect="non-scaling-stroke"
            />
          );
        })}
      </g>
    </svg>
  );
}

function MapNode({
  title,
  subtitle,
  icon: Icon,
  role,
  selected,
  linked,
  onClick,
}: {
  title: string;
  subtitle: string;
  icon: LucideIcon;
  role: string;
  selected: boolean;
  linked: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className="route-map-node"
      data-linked={linked}
      aria-label={`${role} ${title} · ${subtitle}`}
      aria-pressed={selected}
      title={`${title} · ${subtitle}`}
      onClick={onClick}
    >
      <Icon size={17} aria-hidden="true" />
      <span>
        <strong>{title}</strong>
        <small>{subtitle}</small>
      </span>
    </button>
  );
}

function PathInspector({
  path,
  tab,
  legacy,
  config_path,
  disabled,
  onEdit,
  onAccounts,
  onSelect,
}: Pick<
  RoutingBrowserProps,
  "legacy" | "config_path" | "disabled" | "onEdit" | "onAccounts" | "onSelect"
> & {
  path: RoutingPath;
  tab: NonNullable<RoutingSelection["node"]>;
}) {
  const { profile, route } = path;
  const item = tab === "profile" ? profile : (route ?? profile);
  if (!item) return null;
  const heading =
    tab === "target"
      ? path.target
      : tab === "route" && !route
        ? profile?.route_kind
        : item.id;
  const kind =
    tab === "profile"
      ? "Profile"
      : tab === "target"
        ? "Target"
        : legacy
          ? "Routing mode"
          : "Route";
  return (
    <aside className="route-inspector" aria-label="Path details">
      <div className="route-inspector-head">
        <div>
          <small>
            {kind} {item.source.section === "defaults" && "· Defaults"}
          </small>
          <h3>{heading}</h3>
        </div>
        {tab === "target" ? (
          <button type="button" onClick={onAccounts}>
            <UsersRound size={14} aria-hidden="true" /> Accounts
          </button>
        ) : (
          <EditSource
            source={item.source}
            config_path={config_path}
            disabled={disabled}
            onEdit={onEdit}
          />
        )}
      </div>
      {tab === "profile" && profile && <ProfileAddress profile={profile} />}
      {tab === "target" && profile && (
        <div className="route-inspector-accounts">
          <small>Account selection · {profile.id}</small>
          <strong>{path.accounts ?? "Unspecified"}</strong>
          <button
            type="button"
            onClick={() => onSelect(selectionFor(path, "profile"))}
          >
            Inspect profile
          </button>
        </div>
      )}
      {tab !== "profile" && route && (
        <div className="route-inspector-references">
          <small>
            Used by {route.used_by.length}{" "}
            {route.used_by.length === 1 ? "profile" : "profiles"}
          </small>
          <div>
            {route.used_by.map((id) => (
              <button
                key={id}
                type="button"
                onClick={() =>
                  onSelect({
                    profile_id: id,
                    route_id: route.id,
                    node: "profile",
                  })
                }
              >
                {id}
              </button>
            ))}
          </div>
        </div>
      )}
      <dl className="route-inspector-facts">
        {tab === "profile" && route && (
          <div>
            <dt>Route</dt>
            <dd>
              <button
                type="button"
                onClick={() => onSelect(selectionFor(path, "route"))}
              >
                {route.id}
              </button>
            </dd>
          </div>
        )}
        {tab === "route" && route && (
          <div>
            <dt>Target</dt>
            <dd>{route.target}</dd>
          </div>
        )}
        {item.fields.map(({ label, value }) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value || "Not specified"}</dd>
          </div>
        ))}
      </dl>
      <div className="route-inspector-source">
        <small>Saved source</small>
        <code>[{item.source.section}]</code>
        <span title={item.source.path}>{item.source.path}</span>
        {tab === "target" && (
          <EditSource
            source={item.source}
            config_path={config_path}
            disabled={disabled}
            onEdit={onEdit}
          />
        )}
      </div>
    </aside>
  );
}

function EditSource({
  source,
  config_path,
  disabled,
  onEdit,
}: Pick<RoutingBrowserProps, "config_path" | "disabled" | "onEdit"> & {
  source: RoutingSource;
}) {
  if (source.path !== config_path) return <small>Read-only fragment</small>;
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={() => onEdit(source.section.split(".")[0], source.section)}
    >
      <Code2 size={14} aria-hidden="true" /> Edit source
    </button>
  );
}

function ProfileAddress({ profile }: { profile: RoutingProfileSummary }) {
  const gateway = useGateway();
  const [copied, setCopied] = useState("");
  const path = profile.api_path;
  const address =
    gateway.data?.state === "running" && !gateway.error
      ? gateway.data.address
      : undefined;
  const url = address && path ? "http://" + address + path : undefined;
  useEffect(() => {
    setCopied("");
  }, [url]);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(""), 2500);
    return () => window.clearTimeout(timer);
  }, [copied]);

  async function copy() {
    if (!url) return;
    try {
      await navigator.clipboard.writeText(url);
      setCopied("Copied");
    } catch {
      setCopied("Select the address to copy it manually.");
    }
  }

  return (
    <div className="route-inspector-address">
      <div>
        <small>{url ? "API base URL · saved path" : "Saved API path"}</small>
        <code>{url ?? path ?? "No API path"}</code>
      </div>
      {url && (
        <button
          type="button"
          onClick={copy}
          aria-label="Copy profile API base URL"
          title="Copy profile API base URL"
        >
          {copied === "Copied" ? <Check size={15} /> : <Copy size={15} />}
        </button>
      )}
      <span role="status">{copied}</span>
    </div>
  );
}
