import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import gatewayIcon from "../../src-tauri/icons/source.svg";
import { Overview } from "../pages/Overview";
import { Accounts } from "../pages/Accounts";
import { Configuration } from "../pages/Configuration";
import { Routing } from "../pages/Routing";
import { Gateway } from "../pages/Gateway";
import { ConfigurationWorkspaceProvider } from "../lib/configuration";
import { GatewayProvider } from "../lib/gateway";
import { ThemePicker } from "./ThemePicker";

type PageId = (typeof pages)[number]["id"];

const Inspect = lazy(() => import("../pages/Inspect"));

const pages = [
  { id: "overview", title: "Home" },
  { id: "inspect", title: "Activity" },
  { id: "gateway", title: "Gateway" },
  { id: "accounts", title: "Accounts" },
  { id: "routing", title: "Routing" },
  { id: "configuration", title: "Configuration" },
] as const;

function initialPage(): PageId {
  const params = new URLSearchParams(window.location.search);
  return [
    "view",
    "day",
    "request_id",
    "row_id",
    "session_id",
    "node_id",
    "query",
    "provider_id",
    "url_path",
    "status",
    "errors_only",
    "tab",
    "timezone",
  ].some((key) => params.has(key))
    ? "inspect"
    : "overview";
}

export function AppShell() {
  const [active, setActive] = useState<PageId>(initialPage);
  const [visited, setVisited] = useState<Set<PageId>>(() => new Set([active]));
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
        // An already mounted inspector uses the same restore path as Back.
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
      const page = pages[Number(event.key) - 1];
      if (page) {
        event.preventDefault();
        navigate(page.id);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [navigate]);

  return (
    <div className="app-shell">
      <a className="skip-link" href="#page-content">
        Skip to content
      </a>
      <header className="window-toolbar" data-tauri-drag-region>
        <div className="app-brand" data-tauri-drag-region>
          <img className="brand-symbol" src={gatewayIcon} alt="" />
          <span className="brand-wordmark">Tokn Gateway</span>
        </div>
        <div className="window-actions">
          <ThemePicker />
        </div>
      </header>
      <nav className="main-navigation" aria-label="Main navigation">
        {pages.map((page, index) => (
          <button
            key={page.id}
            type="button"
            onClick={() => navigate(page.id)}
            aria-current={active === page.id ? "page" : undefined}
            aria-keyshortcuts={`Meta+${index + 1} Control+${index + 1}`}
            title={`${page.title} (⌘${index + 1} or Ctrl+${index + 1})`}
          >
            {page.title}
          </button>
        ))}
      </nav>
      <ConfigurationWorkspaceProvider
        enabled={visited.has("routing") || visited.has("configuration")}
        active={active === "routing" || active === "configuration"}
      >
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
                      <GatewayProvider>
                        <Gateway active={active === "gateway"} />
                      </GatewayProvider>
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
  );
}
