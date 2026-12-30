import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import {
  ChartNoAxesCombined,
  MessagesSquare,
  Network,
  PanelRight,
  Radio,
  Settings2,
  UsersRound,
  X,
} from "lucide-react";
import gatewayIcon from "../../src-tauri/icons/source.svg";
import { Live } from "../pages/Live";
import { Overview } from "../pages/Overview";
import { browser } from "../lib/api";
import { appendRequestFilters } from "../lib/inspect-query";
import { Accounts, useAccountDirectory } from "../pages/Accounts";
import { Configuration } from "../pages/Configuration";
import { Routing } from "../pages/Routing";
import { Gateway } from "../pages/Gateway";
import {
  ConfigurationWorkspaceProvider,
  useConfigurationWorkspace,
} from "../lib/configuration";
import { GatewayProvider } from "../lib/gateway";
import { GatewayIndicator } from "./GatewayIndicator";
import { ThemePicker } from "./ThemePicker";
import type { InvestigationChange } from "../inspect/app";
import type { RoutingFocus as PolicyFocus } from "./routing/routing-paths";
import type { RequestFilters, RequestSummary } from "../lib/types";

const Inspect = lazy(() => import("../pages/Inspect"));

const spaces = [
  { id: "live", title: "Live", icon: Radio, shortcut: 0 },
  { id: "inspect", title: "Investigate", icon: MessagesSquare, shortcut: 2 },
  { id: "routing", title: "Routing", icon: Network, shortcut: 5 },
  { id: "overview", title: "Trends", icon: ChartNoAxesCombined, shortcut: 1 },
] as const;
type Space = (typeof spaces)[number]["id"];
type Panel = "gateway" | "accounts" | "configuration";

const tools = [
  { id: "accounts", label: "Accounts", icon: UsersRound, shortcut: 4 },
  { id: "configuration", label: "Configuration", icon: Settings2, shortcut: 6 },
] as const;

function navigationHint(title: string, shortcut: number) {
  return browser
    ? { title }
    : {
        title: `${title} (⌘${shortcut})`,
        "aria-keyshortcuts": `Meta+${shortcut} Control+${shortcut}`,
      };
}

function openHistory(
  day: string,
  request?: Pick<RequestSummary, "request_id" | "row_id">,
  filters: Partial<RequestFilters> = {},
) {
  const url = new URL(window.location.href);
  const timezone = url.searchParams.get("timezone");
  url.search = new URLSearchParams({ day }).toString();
  if (timezone) url.searchParams.set("timezone", timezone);
  appendRequestFilters(url.searchParams, filters);
  if (request) {
    url.searchParams.set("request_id", request.request_id);
    url.searchParams.set("row_id", request.row_id);
  }
  if (url.href !== window.location.href) {
    window.history.pushState(null, "", url);
  }
  window.dispatchEvent(new PopStateEvent("popstate"));
}

export function AppShell() {
  const [space, setSpace] = useState<Space>(() =>
    window.location.search ? "inspect" : "live",
  );
  const [panel, setPanel] = useState<Panel>();
  const [visited, setVisited] = useState<Set<Space | Panel>>(
    () => new Set([space]),
  );
  const [focus, setFocus] = useState<PolicyFocus>();
  const [change, setChange] = useState<InvestigationChange>();
  const [show_path, setShowPath] = useState(false);
  const [editing, setEditing] = useState<string>();
  const directory = useAccountDirectory();
  const drawer = useRef<HTMLElement>(null);
  const opener = useRef<HTMLElement | undefined>(undefined);
  const path_available = space === "inspect" && change?.view !== "sessions";
  const config_active =
    panel === "configuration" ||
    (!panel &&
      (space === "routing" || (path_available && show_path && !!editing)));

  const closePanel = useCallback(() => {
    setPanel(undefined);
    const button = opener.current;
    if (button)
      requestAnimationFrame(() => button.focus({ preventScroll: true }));
  }, []);
  const navigate = useCallback(
    (next: Space | Panel) => {
      setVisited((prev) => (prev.has(next) ? prev : new Set([...prev, next])));
      if (
        next !== "accounts" &&
        next !== "configuration" &&
        next !== "gateway"
      ) {
        setPanel(undefined);
        setSpace(next);
        return;
      }
      if (panel === next) {
        closePanel();
        return;
      }
      if (!panel && document.activeElement instanceof HTMLElement)
        opener.current = document.activeElement;
      setPanel(next);
    },
    [panel, closePanel],
  );

  useEffect(() => {
    if (panel) drawer.current?.focus({ preventScroll: true });
  }, [panel]);

  useEffect(() => {
    function handle(event: KeyboardEvent) {
      if (event.defaultPrevented || document.querySelector("dialog[open]"))
        return;
      const editing = event
        .composedPath()
        .some(
          (target) =>
            target instanceof HTMLElement &&
            (target.matches("input, textarea, select") ||
              target.isContentEditable),
        );
      if (editing) return;
      if (event.key === "Escape" && panel) {
        event.preventDefault();
        closePanel();
        return;
      }
      // Browsers reserve these combinations for zoom and tab selection.
      if (
        browser ||
        !(event.metaKey || event.ctrlKey) ||
        event.altKey ||
        event.shiftKey
      )
        return;
      const next =
        event.key === "3"
          ? "gateway"
          : [...spaces, ...tools].find(
              ({ shortcut }) => String(shortcut) === event.key,
            )?.id;
      if (next) {
        event.preventDefault();
        navigate(next);
      }
    }
    window.addEventListener("keydown", handle);
    return () => window.removeEventListener("keydown", handle);
  }, [navigate, panel, closePanel]);

  function openPolicy(next: PolicyFocus) {
    setFocus(next);
    navigate("routing");
  }

  return (
    <GatewayProvider>
      <ConfigurationWorkspaceProvider enabled active={config_active}>
        <div className="app-shell">
          <a className="skip-link" href="#page-content">
            Skip to content
          </a>
          <header className="window-toolbar" data-tauri-drag-region>
            <div
              className="app-brand"
              aria-label="Tokn Gateway"
              data-tauri-drag-region
            >
              <img src={gatewayIcon} alt="" /> <span>Tokn</span>
            </div>
            <nav className="main-navigation" aria-label="Main navigation">
              {spaces.map(({ id, title, icon: Icon, shortcut }) => (
                <button
                  type="button"
                  key={id}
                  aria-current={space === id ? "page" : undefined}
                  {...navigationHint(title, shortcut)}
                  onClick={() => navigate(id)}
                >
                  <Icon size={16} aria-hidden="true" />
                  {title}
                  {id === "routing" && <DraftDot area="routing" />}
                </button>
              ))}
            </nav>
            <GatewayIndicator
              active={panel === "gateway"}
              onOpen={() => navigate("gateway")}
            />
            <div className="toolbar-tools">
              {tools.map(({ id, label, icon: Icon, shortcut }) => (
                <button
                  type="button"
                  key={id}
                  aria-label={label}
                  aria-expanded={panel === id}
                  {...navigationHint(label, shortcut)}
                  onClick={() => navigate(id)}
                >
                  <Icon size={17} aria-hidden="true" />
                  {id === "configuration" && <DraftDot area="configuration" />}
                </button>
              ))}
              {path_available && (
                <button
                  type="button"
                  aria-label="Request context"
                  aria-pressed={show_path}
                  title={
                    show_path ? "Hide request context" : "Show request context"
                  }
                  onClick={() => {
                    setPanel(undefined);
                    setShowPath(!show_path);
                  }}
                >
                  <PanelRight size={17} aria-hidden="true" />
                  <span className="context-shortcut-label">Context</span>
                </button>
              )}
            </div>
          </header>
          <main
            className="app-workspace"
            id="page-content"
            tabIndex={-1}
            ref={(el) => {
              if (el) el.inert = !!panel;
            }}
          >
            {visited.has("live") && (
              <div
                className="page-view page-view-live"
                hidden={space !== "live"}
              >
                <Live
                  active={space === "live" && !panel}
                  onOpen={(request) => {
                    openHistory(request.day, request);
                    navigate("inspect");
                    document.getElementById("page-content")?.focus();
                  }}
                  onGateway={() => navigate("gateway")}
                />
              </div>
            )}
            {visited.has("inspect") && (
              <div
                className="page-view page-view-inspect"
                hidden={space !== "inspect"}
              >
                <Suspense
                  fallback={
                    <p className="page-loading" role="status">
                      Opening request history…
                    </p>
                  }
                >
                  <Inspect
                    change={change}
                    onChange={setChange}
                    editing={editing}
                    setEditing={setEditing}
                    show_path={show_path}
                    onHide={() => setShowPath(false)}
                    onPolicy={openPolicy}
                    directory={directory}
                    onManage={navigate}
                    onRequest={(request) => openHistory(request.day, request)}
                  />
                </Suspense>
              </div>
            )}
            {visited.has("routing") && (
              <div className="page-view" hidden={space !== "routing"}>
                <div className="page-content">
                  <Routing
                    focus={focus}
                    onAccounts={() => navigate("accounts")}
                  />
                </div>
              </div>
            )}
            {visited.has("overview") && (
              <div className="page-view" hidden={space !== "overview"}>
                <div className="page-content">
                  <Overview
                    active={space === "overview"}
                    onOpenDay={(day, filters) => {
                      openHistory(day, undefined, filters);
                      navigate("inspect");
                      document.getElementById("page-content")?.focus();
                    }}
                  />
                </div>
              </div>
            )}
          </main>
          <div
            className="drawer-layer"
            hidden={!panel}
            onClick={(e) => {
              if (e.target === e.currentTarget) closePanel();
            }}
          >
            <aside
              className="control-drawer"
              data-panel={panel}
              ref={drawer}
              tabIndex={-1}
              aria-label="Gateway controls"
            >
              <div className="drawer-heading">
                <button
                  type="button"
                  onClick={closePanel}
                  aria-label="Close controls"
                >
                  <X size={15} /> Back to{" "}
                  {spaces.find((s) => s.id === space)?.title}
                </button>
                <ThemePicker />
              </div>
              <div className="drawer-content" hidden={panel !== "gateway"}>
                {visited.has("gateway") && (
                  <Gateway active={panel === "gateway"} />
                )}
              </div>
              <div className="drawer-content" hidden={panel !== "accounts"}>
                <Accounts
                  active={panel === "accounts"}
                  directory_state={directory}
                />
              </div>
              <div
                className="drawer-content"
                hidden={panel !== "configuration"}
              >
                {visited.has("configuration") && <Configuration />}
              </div>
            </aside>
          </div>
        </div>
      </ConfigurationWorkspaceProvider>
    </GatewayProvider>
  );
}

function DraftDot({ area }: { area: "configuration" | "routing" }) {
  const { document, drafts, field_pending, apply_state } =
    useConfigurationWorkspace();
  const changed =
    (area === "configuration" && field_pending) ||
    document?.sections.some(
      (s) => s.area === area && Object.hasOwn(drafts, s.id),
    );
  const label = changed
    ? "Unsaved changes"
    : apply_state === "saved"
      ? "Apply pending"
      : apply_state === "restart_required"
        ? "Restart required"
        : "";
  return label ? (
    <span className="draft-dot" title={label}>
      <span className="sr-only">{label}</span>
    </span>
  ) : null;
}
