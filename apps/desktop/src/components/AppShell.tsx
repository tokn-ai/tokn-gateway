import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import {
  Activity,
  ChartColumn,
  Network,
  PanelLeftClose,
  PanelLeftOpen,
  Server,
  SlidersHorizontal,
  UsersRound,
} from "lucide-react";
import gatewayIcon from "../../src-tauri/icons/source.svg";
import { Overview } from "../pages/Overview";
import { Accounts } from "../pages/Accounts";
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

const Inspect = lazy(() => import("../pages/Inspect"));

// Keep the original shortcuts independent of the visual order.
const pages = [
  { id: "inspect", title: "Activity", icon: Activity, shortcut: 2 },
  { id: "overview", title: "Usage", icon: ChartColumn, shortcut: 1 },
  { id: "gateway", title: "Gateway", icon: Server, shortcut: 3 },
  { id: "accounts", title: "Accounts", icon: UsersRound, shortcut: 4 },
  { id: "routing", title: "Routing", icon: Network, shortcut: 5 },
  {
    id: "configuration",
    title: "Configuration",
    icon: SlidersHorizontal,
    shortcut: 6,
  },
] as const;

type PageId = (typeof pages)[number]["id"];
const groups = [
  { label: "Monitor", pages: pages.slice(0, 2) },
  { label: "Manage", pages: pages.slice(2) },
];

function Sidebar({
  active,
  navigate,
}: {
  active: PageId;
  navigate: (page: PageId) => void;
}) {
  const { document, drafts, field_pending } = useConfigurationWorkspace();
  return (
    <aside className="app-sidebar" id="sidebar">
      <nav className="main-navigation" aria-label="Main navigation">
        {groups.map((group) => (
          <div role="group" aria-label={group.label} key={group.label}>
            <span className="sidebar-label" aria-hidden="true">
              {group.label}
            </span>
            {group.pages.map(({ id, title, icon: Icon, shortcut }) => {
              const unsaved =
                (id === "configuration" && field_pending) ||
                ((id === "routing" || id === "configuration") &&
                  document?.sections.some(
                    (section) =>
                      section.area === id && Object.hasOwn(drafts, section.id),
                  ));
              const name = unsaved ? title + ", unsaved changes" : title;
              return (
                <button
                  key={id}
                  type="button"
                  onClick={() => navigate(id)}
                  aria-label={name}
                  aria-current={active === id ? "page" : undefined}
                  aria-keyshortcuts={`Meta+${shortcut} Control+${shortcut}`}
                  title={`${name} (⌘${shortcut} or Ctrl+${shortcut})`}
                >
                  <Icon size={17} strokeWidth={1.8} aria-hidden="true" />
                  <span className="nav-text">{title}</span>
                  {unsaved && <span className="nav-draft" aria-hidden="true" />}
                </button>
              );
            })}
          </div>
        ))}
      </nav>
      <div className="sidebar-appearance">
        <span className="sidebar-label">Appearance</span>
        <ThemePicker />
      </div>
    </aside>
  );
}

export function AppShell() {
  const [active, setActive] = useState<PageId>("inspect");
  const [visited, setVisited] = useState<Set<PageId>>(() => new Set([active]));
  const [collapsed, setCollapsed] = useState(false);

  const navigate = useCallback((page: PageId) => {
    setVisited((previous) =>
      previous.has(page) ? previous : new Set([...previous, page]),
    );
    setActive(page);
  }, []);

  const openDay = useCallback(
    (day: string) => {
      const url = new URL(window.location.href);
      const timezone = url.searchParams.get("timezone");
      url.search = new URLSearchParams({ day }).toString();
      if (timezone) url.searchParams.set("timezone", timezone);
      if (url.href !== window.location.href) {
        window.history.pushState(null, "", url);
        window.dispatchEvent(new PopStateEvent("popstate"));
      }
      navigate("inspect");
      document.getElementById("page-content")?.focus();
    },
    [navigate],
  );

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        !(event.metaKey || event.ctrlKey) ||
        event.altKey ||
        event.shiftKey ||
        event.defaultPrevented ||
        document.querySelector("dialog[open]")
      )
        return;
      if (
        event
          .composedPath()
          .some(
            (target) =>
              target instanceof HTMLElement &&
              (target.matches("input, textarea, select") ||
                target.isContentEditable),
          )
      )
        return;
      const page = pages.find((item) => event.key === String(item.shortcut));
      if (page) {
        event.preventDefault();
        navigate(page.id);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [navigate]);

  const collapse_label = collapsed ? "Expand sidebar" : "Collapse sidebar";
  const ToggleIcon = collapsed ? PanelLeftOpen : PanelLeftClose;
  return (
    <GatewayProvider>
      <div className="app-shell" data-collapsed={collapsed}>
        <a className="skip-link" href="#page-content">
          Skip to content
        </a>
        <header className="window-toolbar" data-tauri-drag-region>
          <div className="app-brand" data-tauri-drag-region>
            <img className="brand-symbol" src={gatewayIcon} alt="" />
            <span className="brand-wordmark">Tokn Gateway</span>
          </div>
          <button
            type="button"
            title={collapse_label}
            aria-label={collapse_label}
            className="sidebar-toggle"
            aria-controls="sidebar"
            aria-expanded={!collapsed}
            onClick={() => setCollapsed(!collapsed)}
          >
            <ToggleIcon size={16} aria-hidden="true" />
          </button>
          <GatewayIndicator onOpen={() => navigate("gateway")} />
        </header>
        <ConfigurationWorkspaceProvider
          enabled={visited.has("routing") || visited.has("configuration")}
          active={active === "routing" || active === "configuration"}
        >
          <Sidebar active={active} navigate={navigate} />
          <main id="page-content" className="app-workspace" tabIndex={-1}>
            {pages.map(
              (page) =>
                visited.has(page.id) && (
                  <div
                    key={page.id}
                    className={
                      page.id === "inspect"
                        ? "page-view page-view-inspect"
                        : "page-view"
                    }
                    hidden={active !== page.id}
                  >
                    <div className="page-content">
                      {page.id === "overview" && (
                        <Overview onNavigate={navigate} onOpenDay={openDay} />
                      )}
                      {page.id === "gateway" && (
                        <Gateway active={active === "gateway"} />
                      )}
                      {page.id === "accounts" && <Accounts />}
                      {page.id === "routing" && <Routing />}
                      {page.id === "configuration" && <Configuration />}
                      {page.id === "inspect" && (
                        <Suspense
                          fallback={
                            <p className="page-loading" role="status">
                              Loading activity…
                            </p>
                          }
                        >
                          <Inspect />
                        </Suspense>
                      )}
                    </div>
                  </div>
                ),
            )}
          </main>
        </ConfigurationWorkspaceProvider>
      </div>
    </GatewayProvider>
  );
}
