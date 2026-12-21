import inspectorStyles from "./styles.css?inline";
import readerStyles from "./reader.css?inline";
import imageStyles from "./images.css?inline";
import sectionStyles from "./request-sections.css?inline";
import sessionStyles from "./session-detail.css?inline";
import { LitElement, html, nothing, unsafeCSS, type PropertyValues } from "lit";
import { guard } from "lit/directives/guard.js";
import {
  appendRequestFilters,
  requestFamilies,
  requestOperation,
  webActionsQuery,
} from "../lib/inspect-query";
import { api } from "../lib/tauri";
import { InspectorError, readInspector, isAbortError } from "./api";
import {
  eventDetail,
  formatTimestamp,
  requestKey,
  requestOutcome,
} from "./format";
import { investigationTarget, requestTimeline } from "./request-timeline";
import { renderRequestSnapshot } from "./request-snapshot";
import { detailTabs, parseDetailTab } from "./detail-tabs";
import { requestKind } from "./llm-request";
import "./request-detail";
import "./request-list";
import "./session-views";
import type {
  DetailTab,
  LatestRequests,
  LoadState,
  RequestDay,
  RequestDetail,
  RequestFilters,
  RequestPage,
  RequestSummary,
  RequestUrlPath,
  SessionDetail,
  SessionNodeDetail,
  SessionNodeSummary,
  SessionSummary,
  SessionUsage,
  TimezoneMode,
  ViewName,
  WebActions,
} from "./types";

const PAGE_LIMIT = 100;

export interface InvestigationChange {
  request?: RequestSummary;
  detail?: RequestDetail;
  view: ViewName;
  count: number;
  loading: boolean;
  filtered: boolean;
}

function errorMessage(error: unknown, fallback: string): string {
  return error instanceof Error ? error.message : fallback;
}

function emptyFilters(): RequestFilters {
  return {
    query: "",
    provider_id: "",
    url_path: "",
    status: "",
    errors_only: false,
    has_image_input: false,
  };
}

function requestDay(ts: number): string {
  return new Date(ts).toISOString().slice(0, 10);
}

type HistoryMode = "push" | "replace" | null;

class InspectApp extends LitElement {
  static properties = {
    active_view: { type: String, attribute: "view", reflect: true },
    filters_open: { state: true },
    requests: { attribute: false },
    request_days: { attribute: false },
    selected_day: { type: String },
    selected_request: { attribute: false },
    selected_request_id: { type: String },
    selected_request_row_id: { type: String },
    selected_request_detail: { attribute: false },
    request_list_state: { type: String },
    request_list_error: { type: String },
    request_detail_state: { type: String },
    request_detail_error: { type: String },
    next_cursor: { type: String },
    loading_more: { type: Boolean },
    load_more_error: { type: String },
    search_query: { type: String },
    provider_id: { type: String },
    url_path: { type: String },
    request_url_paths: { attribute: false },
    request_url_paths_loading: { type: Boolean },
    request_url_paths_error: { type: String },
    status_filter: { type: String },
    errors_only: { type: Boolean },
    has_image_input: { state: true },
    operation: { state: true },
    applied_filters: { attribute: false },
    active_detail_tab: { type: String },
    timezone: { type: String },
    request_days_loading: { type: Boolean },
    request_days_error: { type: String },
    sessions: { attribute: false },
    selected_session: { attribute: false },
    selected_session_detail: { attribute: false },
    selected_session_usage: { attribute: false },
    sessions_loading: { type: Boolean },
    sessions_error: { type: String },
    session_search_query: { type: String },
    session_detail_state: { type: String },
    session_detail_error: { type: String },
    session_usage_state: { type: String },
    session_usage_error: { type: String },
    selected_session_node_id: { type: String },
    selected_session_node_detail: { attribute: false },
    session_node_state: { type: String },
    session_node_error: { type: String },
  };

  declare active_view: ViewName;
  declare filters_open: boolean;
  declare requests: RequestSummary[];
  declare request_days: RequestDay[];
  declare selected_day: string | undefined;
  declare selected_request: RequestSummary | undefined;
  declare selected_request_id: string | undefined;
  declare selected_request_row_id: string | undefined;
  declare selected_request_detail: RequestDetail | undefined;
  declare request_list_state: LoadState;
  declare request_list_error: string | undefined;
  declare request_detail_state: LoadState;
  declare request_detail_error: string | undefined;
  declare next_cursor: string | undefined;
  declare loading_more: boolean;
  declare load_more_error: string | undefined;
  declare search_query: string;
  declare provider_id: string;
  declare url_path: string;
  declare request_url_paths: RequestUrlPath[];
  declare request_url_paths_loading: boolean;
  declare request_url_paths_error: string | undefined;
  declare status_filter: string;
  declare errors_only: boolean;
  declare has_image_input: boolean;
  declare operation: RequestFilters["operation"];
  declare applied_filters: RequestFilters;
  declare active_detail_tab: DetailTab;
  declare timezone: TimezoneMode;
  declare request_days_loading: boolean;
  declare request_days_error: string | undefined;
  declare sessions: SessionSummary[];
  declare selected_session: SessionSummary | undefined;
  declare selected_session_detail: SessionDetail | undefined;
  declare selected_session_usage: SessionUsage | undefined;
  declare sessions_loading: boolean;
  declare sessions_error: string | undefined;
  declare session_search_query: string;
  declare session_detail_state: LoadState;
  declare session_detail_error: string | undefined;
  declare session_usage_state: LoadState;
  declare session_usage_error: string | undefined;
  declare selected_session_node_id: string | undefined;
  declare selected_session_node_detail: SessionNodeDetail | undefined;
  declare session_node_state: LoadState;
  declare session_node_error: string | undefined;

  private request_load_id = 0;
  private request_detail_load_id = 0;
  private session_detail_load_id = 0;
  private session_usage_load_id = 0;
  private session_node_load_id = 0;
  private session_list_load_id = 0;
  private request_days_load_id = 0;
  private request_url_paths_load_id = 0;
  private sessions_loaded = false;
  private requested_request_id: string | undefined;
  private requested_request_row_id: string | undefined;
  private requested_session_id: string | undefined;
  private requested_session_node_id: string | undefined;
  private request_rows_context: string | undefined;
  private request_controller: AbortController | undefined;
  private request_url_paths_controller: AbortController | undefined;
  private request_detail_controller: AbortController | undefined;
  private session_list_controller: AbortController | undefined;
  private session_list_load: Promise<boolean> | undefined;
  private session_detail_controller: AbortController | undefined;
  private session_usage_controller: AbortController | undefined;
  private session_node_controller: AbortController | undefined;
  private navigation_workflow_id = 0;
  private readonly popstate_handler = () => void this.restoreFromHistory();

  constructor() {
    super();
    this.active_view = "requests";
    this.filters_open = false;
    this.requests = [];
    this.request_days = [];
    this.sessions = [];
    this.request_list_state = "idle";
    this.request_detail_state = "idle";
    this.setRequestFilters(emptyFilters());
    this.request_url_paths = [];
    this.request_url_paths_loading = false;
    this.active_detail_tab = "overview";
    this.timezone = "local";
    this.loading_more = false;
    this.request_days_loading = false;
    this.sessions_loading = false;
    this.session_search_query = "";
    this.session_detail_state = "idle";
    this.session_usage_state = "idle";
    this.session_node_state = "idle";
  }

  static styles = [
    inspectorStyles,
    readerStyles,
    imageStyles,
    sectionStyles,
    sessionStyles,
  ].map((style) => unsafeCSS(style));

  protected updated(changed: PropertyValues<this>) {
    const requests = this.active_view === "requests";
    if (
      changed.has("active_view") ||
      changed.has("selected_request") ||
      changed.has("selected_request_detail") ||
      changed.has("requests") ||
      changed.has("request_list_state") ||
      changed.has("applied_filters") ||
      changed.has("sessions") ||
      changed.has("sessions_loading") ||
      changed.has("session_search_query")
    ) {
      this.dispatchEvent(
        new CustomEvent<InvestigationChange>("investigation-change", {
          bubbles: true,
          composed: true,
          detail: {
            request: requests ? this.selected_request : undefined,
            detail: requests ? this.selected_request_detail : undefined,
            view: this.active_view,
            count: requests
              ? this.requests.length
              : this.filteredSessions().length,
            loading: requests
              ? this.request_list_state === "loading"
              : this.sessions_loading,
            filtered: requests
              ? this.hasAppliedFilters()
              : !!this.session_search_query.trim(),
          },
        }),
      );
    }
  }

  connectedCallback() {
    super.connectedCallback();
    this.restoreUrlState();
    window.addEventListener("popstate", this.popstate_handler);
    void this.loadInitialData();
  }

  disconnectedCallback() {
    window.removeEventListener("popstate", this.popstate_handler);
    this.request_controller?.abort();
    this.request_url_paths_controller?.abort();
    this.request_detail_controller?.abort();
    this.session_list_controller?.abort();
    this.session_detail_controller?.abort();
    this.session_usage_controller?.abort();
    this.session_node_controller?.abort();
    super.disconnectedCallback();
  }

  private setRequestFilters(filters: RequestFilters) {
    this.search_query = filters.query;
    this.provider_id = filters.provider_id;
    this.url_path = filters.url_path;
    this.status_filter = filters.status;
    this.errors_only = filters.errors_only;
    this.has_image_input = filters.has_image_input;
    this.operation = filters.operation;
    this.applied_filters = filters;
  }

  private restoreUrlState() {
    const params = new URLSearchParams(window.location.search);
    this.active_view =
      params.get("view") === "sessions" ? "sessions" : "requests";
    const day = params.get("day");
    this.selected_day =
      day && /^\d{4}-\d{2}-\d{2}$/.test(day) ? day : undefined;
    const status = params.get("status") ?? "";
    const enabled = (key: string) =>
      params.get(key) === "true" || params.get(key) === "1";
    this.setRequestFilters({
      query: params.get("query") ?? "",
      provider_id: params.get("provider_id") ?? "",
      url_path: params.get("url_path") ?? "",
      status: /^\d{3}$/.test(status) ? status : "",
      errors_only: enabled("errors_only"),
      has_image_input: enabled("has_image_input"),
      operation: enabled("images_only")
        ? "images"
        : requestOperation(params.get("operation")),
    });
    this.requested_request_id = params.get("request_id") ?? undefined;
    const row_id = params.get("row_id");
    this.requested_request_row_id =
      row_id && /^-?\d+$/.test(row_id) ? row_id : undefined;
    this.active_detail_tab = parseDetailTab(params.get("tab"));
    this.requested_session_id = params.has("session_id")
      ? (params.get("session_id") ?? "")
      : undefined;
    this.requested_session_node_id = params.get("node_id") ?? undefined;
    this.timezone = params.get("timezone") === "utc" ? "utc" : "local";
  }

  private selectedRequestDay(): string | undefined {
    return (
      this.selected_request_detail?.day ??
      this.selected_request?.day ??
      this.selected_day
    );
  }

  private get selectedKey() {
    const day = this.selectedRequestDay();
    return day && this.selected_request_row_id
      ? requestKey({ day, row_id: this.selected_request_row_id })
      : undefined;
  }

  private get singlePane() {
    return this.clientWidth <= 620;
  }

  private syncUrl(mode: Exclude<HistoryMode, null> = "replace") {
    const params = new URLSearchParams();
    if (this.active_view === "sessions") {
      params.set("view", "sessions");
      const session_id =
        this.selected_session?.session_id ?? this.requested_session_id;
      if (session_id !== undefined) {
        params.set("session_id", session_id);
      }
      if (this.selected_session_node_id) {
        params.set("node_id", this.selected_session_node_id);
      }
    } else {
      const day = this.selected_request_id
        ? this.selectedRequestDay()
        : this.selected_day;
      if (day) {
        params.set("day", day);
      }
      appendRequestFilters(params, this.applied_filters);
      if (this.selected_request_id) {
        params.set("request_id", this.selected_request_id);
        if (this.selected_request_row_id) {
          params.set("row_id", this.selected_request_row_id);
        }
        params.set("tab", this.active_detail_tab);
      }
    }
    params.set("timezone", this.timezone);
    const query = params.toString();
    const url = `${window.location.pathname}${query ? `?${query}` : ""}`;
    if (`${window.location.pathname}${window.location.search}` === url) {
      return;
    }
    if (mode === "push") {
      window.history.pushState(null, "", url);
    } else {
      window.history.replaceState(null, "", url);
    }
  }

  private async loadInitialData() {
    const workflow_id = ++this.navigation_workflow_id;
    await this.loadUrlState(workflow_id, true);
  }

  private async restoreFromHistory() {
    const workflow_id = ++this.navigation_workflow_id;
    this.request_controller?.abort();
    this.request_detail_controller?.abort();
    this.session_detail_controller?.abort();
    this.session_node_controller?.abort();
    this.resetRequestSelection();
    this.resetSessionSelection();
    this.restoreUrlState();
    if (this.active_view === "requests") {
      this.requests = [];
      this.next_cursor = undefined;
      this.request_rows_context = undefined;
    }
    await this.loadUrlState(workflow_id);
  }

  private async loadUrlState(workflow_id: number, initial = false) {
    const requested_request_id = this.requested_request_id;
    const requested_request_row_id = this.requested_request_row_id;
    if (this.active_view === "sessions") {
      const requested_session_id = this.requested_session_id;
      const requested_node_id = this.requested_session_node_id;
      const loaded = await this.ensureSessionsLoaded();
      if (
        !loaded ||
        workflow_id !== this.navigation_workflow_id ||
        requested_session_id === undefined
      ) {
        return;
      }
      await this.loadSession(
        requested_session_id,
        this.sessions.find(
          (session) => session.session_id === requested_session_id,
        ),
        false,
        null,
        requested_node_id,
      );
      return;
    }
    const loaded = await this.loadRequestsView();
    if (!loaded || workflow_id !== this.navigation_workflow_id) {
      return;
    }
    if (!this.selected_day) return;
    // Opening the app should surface the latest problem. History entries without
    // a selection (including a closed detail) must restore the summary instead.
    const summary = requested_request_id
      ? this.requests.find(
          (request) =>
            request.request_id === requested_request_id &&
            (!requested_request_row_id ||
              request.row_id === requested_request_row_id),
        )
      : initial
        ? investigationTarget(this.requests)
        : undefined;
    const id = requested_request_id ?? summary?.request_id;
    if (id) {
      await this.loadRequestDetail(
        this.selected_day,
        id,
        summary?.row_id ?? requested_request_row_id,
        summary,
        false,
        "replace",
      );
      if (summary && workflow_id === this.navigation_workflow_id) {
        this.revealRequest(summary);
      }
    }
  }

  private async loadLatestRequests(): Promise<boolean> {
    this.request_controller?.abort();
    const controller = new AbortController();
    this.request_controller = controller;
    const load_id = ++this.request_load_id;
    this.requests = [];
    this.next_cursor = undefined;
    this.request_rows_context = undefined;
    this.request_list_state = "loading";
    this.request_list_error = undefined;
    try {
      const page = await readInspector<LatestRequests>(
        `/api/requests/latest?limit=${PAGE_LIMIT}`,
        controller.signal,
      );
      if (
        load_id !== this.request_load_id ||
        this.request_controller !== controller
      ) {
        return false;
      }
      this.selected_day = page.day ?? undefined;
      this.requests = page.requests;
      void this.resolveWebActions(page.requests);
      this.next_cursor = page.next_cursor ?? undefined;
      this.request_rows_context = this.requestContext(
        this.selected_day,
        emptyFilters(),
      );
      this.request_list_state = "ready";
      this.syncUrl();
      return true;
    } catch (error) {
      if (load_id === this.request_load_id && !isAbortError(error)) {
        this.request_list_state = "error";
        this.request_list_error = errorMessage(
          error,
          "Unable to load recent requests",
        );
      }
      return false;
    } finally {
      if (this.request_controller === controller) {
        this.request_controller = undefined;
      }
    }
  }

  private requestContext(
    day = this.selected_day,
    filters = this.applied_filters,
  ): string | undefined {
    return day ? this.requestParams(day, filters).toString() : undefined;
  }

  private async resolveWebActions(page: RequestSummary[]) {
    const query = webActionsQuery(page);
    if (!query) return;
    // A missing capture or failed lookup leaves the generic Web label.
    // Selecting the request can still open and retry its full details.
    const actions = await api
      .inspect<Record<string, WebActions>>(query)
      .catch(() => undefined);
    if (!actions || !this.isConnected) return;
    // Match the original row objects so appending another page is safe and
    // a late result cannot overwrite a refreshed list, even for the same day.
    const updates = new Map<RequestSummary, RequestSummary>();
    for (const row of page) {
      if (row.day === query.day && Object.hasOwn(actions, row.request_id)) {
        updates.set(row, { ...row, web_actions: actions[row.request_id] });
      }
    }
    if (!updates.size || !this.requests.some((row) => updates.has(row))) return;
    this.requests = this.requests.map((row) => updates.get(row) ?? row);
    if (this.selected_request && updates.has(this.selected_request)) {
      this.selected_request = updates.get(this.selected_request);
    }
  }

  private requestParams(
    day: string,
    filters: RequestFilters,
    cursor?: string,
  ): URLSearchParams {
    const params = new URLSearchParams({ day, limit: String(PAGE_LIMIT) });
    appendRequestFilters(params, filters);
    if (cursor) {
      params.set("cursor", cursor);
    }
    return params;
  }

  private async loadRequests(append = false): Promise<boolean> {
    const day = this.selected_day;
    if (!day) {
      this.request_list_state = "idle";
      this.requests = [];
      this.next_cursor = undefined;
      this.request_rows_context = undefined;
      return false;
    }
    const filters = { ...this.applied_filters };
    const context = this.requestContext(day, filters);
    const cursor = append ? this.next_cursor : undefined;
    if (append && (!cursor || this.request_rows_context !== context)) {
      return false;
    }
    this.request_controller?.abort();
    const controller = new AbortController();
    this.request_controller = controller;
    const load_id = ++this.request_load_id;
    if (append) {
      this.loading_more = true;
      this.load_more_error = undefined;
    } else {
      this.loading_more = false;
      if (this.request_rows_context !== context) {
        this.requests = [];
        this.next_cursor = undefined;
        this.request_rows_context = undefined;
      }
      this.request_list_state = "loading";
      this.request_list_error = undefined;
      this.load_more_error = undefined;
    }
    try {
      const page = await readInspector<RequestPage>(
        `/api/requests?${this.requestParams(day, filters, cursor).toString()}`,
        controller.signal,
      );
      if (
        load_id !== this.request_load_id ||
        this.request_controller !== controller ||
        this.requestContext() !== context
      ) {
        return false;
      }
      if (append) {
        const existing = new Set(
          this.requests.map((request) => requestKey(request)),
        );
        this.requests = [
          ...this.requests,
          ...page.requests.filter(
            (request) => !existing.has(requestKey(request)),
          ),
        ];
      } else {
        this.requests = page.requests;
      }
      void this.resolveWebActions(page.requests);
      this.next_cursor = page.next_cursor ?? undefined;
      this.request_rows_context = context;
      this.request_list_state = "ready";
      return true;
    } catch (error) {
      if (load_id !== this.request_load_id || isAbortError(error)) {
        return false;
      }
      if (error instanceof InspectorError && error.status === 503) {
        this.markRequestDayUnavailable(day);
      }
      if (append) {
        this.load_more_error = errorMessage(
          error,
          "Unable to load more requests",
        );
      } else {
        this.request_list_state = "error";
        this.request_list_error = errorMessage(
          error,
          "Unable to load requests",
        );
      }
      return false;
    } finally {
      if (load_id === this.request_load_id) {
        this.loading_more = false;
      }
      if (this.request_controller === controller) {
        this.request_controller = undefined;
      }
    }
  }

  private async loadRequestDays() {
    const load_id = ++this.request_days_load_id;
    this.request_days_loading = true;
    this.request_days_error = undefined;
    try {
      const request_days =
        await readInspector<RequestDay[]>("/api/request-days");
      if (load_id === this.request_days_load_id) {
        this.request_days = request_days;
      }
    } catch (error) {
      if (load_id === this.request_days_load_id) {
        this.request_days_error = errorMessage(
          error,
          "Unable to load request day states",
        );
      }
    } finally {
      if (load_id === this.request_days_load_id) {
        this.request_days_loading = false;
      }
    }
  }

  private async loadRequestUrlPaths(day: string) {
    this.request_url_paths_controller?.abort();
    const controller = new AbortController();
    this.request_url_paths_controller = controller;
    const load_id = ++this.request_url_paths_load_id;
    this.request_url_paths_loading = true;
    this.request_url_paths_error = undefined;
    try {
      const params = new URLSearchParams({ day });
      const paths = await readInspector<RequestUrlPath[]>(
        `/api/request-url-paths?${params.toString()}`,
        controller.signal,
      );
      if (
        load_id === this.request_url_paths_load_id &&
        this.selected_day === day
      ) {
        this.request_url_paths = paths;
      }
    } catch (error) {
      if (load_id === this.request_url_paths_load_id && !isAbortError(error)) {
        this.request_url_paths = [];
        this.request_url_paths_error = errorMessage(
          error,
          "Unable to load URL paths",
        );
      }
    } finally {
      if (load_id === this.request_url_paths_load_id) {
        this.request_url_paths_loading = false;
      }
      if (this.request_url_paths_controller === controller) {
        this.request_url_paths_controller = undefined;
      }
    }
  }

  private markRequestDayUnavailable(day: string) {
    if (this.request_days.some((candidate) => candidate.day === day)) {
      this.request_days = this.request_days.map((candidate) =>
        candidate.day === day
          ? { ...candidate, state: "unavailable" }
          : candidate,
      );
    } else {
      this.request_days = [{ day, state: "unavailable" }, ...this.request_days];
    }
  }

  private resetRequestSelection() {
    this.request_detail_controller?.abort();
    this.request_detail_controller = undefined;
    this.request_detail_load_id += 1;
    this.selected_request = undefined;
    this.selected_request_id = undefined;
    this.selected_request_row_id = undefined;
    this.selected_request_detail = undefined;
    this.request_detail_state = "idle";
    this.request_detail_error = undefined;
    this.active_detail_tab = "overview";
  }

  private resetSessionSelection() {
    this.session_detail_controller?.abort();
    this.session_usage_controller?.abort();
    this.session_node_controller?.abort();
    this.session_detail_controller = undefined;
    this.session_usage_controller = undefined;
    this.session_node_controller = undefined;
    this.session_detail_load_id += 1;
    this.session_usage_load_id += 1;
    this.session_node_load_id += 1;
    this.requested_session_id = undefined;
    this.requested_session_node_id = undefined;
    this.selected_session = undefined;
    this.selected_session_detail = undefined;
    this.selected_session_usage = undefined;
    this.selected_session_node_id = undefined;
    this.selected_session_node_detail = undefined;
    this.session_detail_state = "idle";
    this.session_detail_error = undefined;
    this.session_usage_state = "idle";
    this.session_usage_error = undefined;
    this.session_node_state = "idle";
    this.session_node_error = undefined;
  }

  private async closeRequestDetail() {
    const selected_key = this.selectedKey;
    ++this.navigation_workflow_id;
    this.resetRequestSelection();
    this.syncUrl("push");
    if (!selected_key) {
      return;
    }
    await this.updateComplete;
    const rows = this.renderRoot.querySelectorAll<HTMLButtonElement>(
      "request-list [data-request-key]",
    );
    [...rows].find((row) => row.dataset.requestKey === selected_key)?.focus();
  }

  private async closeSessionDetail() {
    const session_id =
      this.selected_session?.session_id ?? this.requested_session_id;
    ++this.navigation_workflow_id;
    this.resetSessionSelection();
    this.syncUrl("push");
    if (session_id === undefined || !this.singlePane) {
      return;
    }
    await this.updateComplete;
    const rows = this.renderRoot.querySelectorAll<HTMLButtonElement>(
      "session-list [data-session-id]",
    );
    [...rows].find((row) => row.dataset.sessionId === session_id)?.focus();
  }

  private async loadRequestDetail(
    day: string,
    request_id: string,
    row_id: string | undefined,
    summary: RequestSummary | undefined,
    preserve: boolean,
    history_mode: HistoryMode = "replace",
  ): Promise<boolean> {
    this.request_detail_controller?.abort();
    const controller = new AbortController();
    this.request_detail_controller = controller;
    const load_id = ++this.request_detail_load_id;
    this.selected_day = day;
    this.selected_request = summary;
    this.selected_request_id = request_id;
    this.selected_request_row_id = row_id;
    if (!preserve) {
      this.selected_request_detail = undefined;
    }
    this.request_detail_state = "loading";
    this.request_detail_error = undefined;
    if (history_mode) {
      this.syncUrl(history_mode);
    }
    try {
      const params = new URLSearchParams({ day, request_id });
      if (row_id) {
        params.set("row_id", row_id);
      }
      const detail = await readInspector<RequestDetail>(
        `/api/request?${params.toString()}`,
        controller.signal,
      );
      if (
        load_id === this.request_detail_load_id &&
        this.request_detail_controller === controller
      ) {
        const locator_changed = this.selected_request_row_id !== detail.row_id;
        this.selected_request_detail = detail;
        this.selected_request_row_id = detail.row_id;
        this.request_detail_state = "ready";
        const reset_tools =
          this.active_detail_tab === "tools" &&
          !detailTabs(requestKind(detail.request)).some(
            ({ id }) => id === "tools",
          );
        if (reset_tools) this.active_detail_tab = "overview";
        if (history_mode || locator_changed || reset_tools) {
          this.syncUrl("replace");
        }
        return true;
      }
      return false;
    } catch (error) {
      if (load_id === this.request_detail_load_id && !isAbortError(error)) {
        this.request_detail_state = "error";
        this.request_detail_error = errorMessage(
          error,
          "Unable to load request detail",
        );
      }
      return false;
    } finally {
      if (this.request_detail_controller === controller) {
        this.request_detail_controller = undefined;
      }
    }
  }

  private async focusRequestBack() {
    if (!this.singlePane) return;
    await this.updateComplete;
    this.renderRoot
      .querySelector<HTMLButtonElement>("request-detail-view .request-back")
      ?.focus();
  }

  private async selectRequest(request: RequestSummary) {
    ++this.navigation_workflow_id;
    const preserve =
      this.selected_request_id === request.request_id &&
      this.selected_request_detail?.day === request.day &&
      this.selected_request_detail.row_id === request.row_id;
    const loading = this.loadRequestDetail(
      request.day,
      request.request_id,
      request.row_id,
      request,
      preserve,
      "push",
    );
    await this.focusRequestBack();
    if (await loading) await this.focusRequestBack();
  }

  private retryRequestDetail() {
    const day =
      this.selected_request_detail?.day ??
      this.selected_request?.day ??
      this.selected_day;
    if (day && this.selected_request_id) {
      void this.loadRequestDetail(
        day,
        this.selected_request_id,
        this.selected_request_row_id,
        this.selected_request,
        Boolean(this.selected_request_detail),
        null,
      );
    }
  }

  private selectDay(day: string) {
    if (day === this.selected_day) {
      return;
    }
    ++this.navigation_workflow_id;
    this.selected_day = day;
    this.request_url_paths = [];
    this.resetRequestSelection();
    this.syncUrl("push");
    void this.loadRequestUrlPaths(day);
    void this.loadRequests();
  }

  private pickerDays(): RequestDay[] {
    if (
      !this.selected_day ||
      this.request_days.some(
        (request_day) => request_day.day === this.selected_day,
      )
    ) {
      return this.request_days;
    }
    return [
      { day: this.selected_day, state: "available" },
      ...this.request_days,
    ];
  }

  private adjacentAvailableDay(offset: -1 | 1): string | undefined {
    const available = this.pickerDays()
      .filter((request_day) => request_day.state === "available")
      .map((request_day) => request_day.day)
      .sort();
    if (!this.selected_day) {
      return undefined;
    }
    const index = available.indexOf(this.selected_day);
    return index < 0 ? undefined : available[index + offset];
  }

  private submitFilters(event: SubmitEvent) {
    event.preventDefault();
    ++this.navigation_workflow_id;
    this.applied_filters = {
      query: this.search_query.trim(),
      provider_id: this.provider_id.trim(),
      url_path: this.url_path,
      status: this.status_filter.trim(),
      errors_only: this.errors_only,
      has_image_input: this.has_image_input,
      operation: this.operation,
    };
    this.resetRequestSelection();
    this.syncUrl("push");
    void this.loadRequests();
  }

  private clearFilters() {
    this.setRequestFilters(emptyFilters());
    ++this.navigation_workflow_id;
    this.resetRequestSelection();
    this.syncUrl("push");
    void this.loadRequests();
  }

  private hasAppliedFilters(): boolean {
    return Object.values(this.applied_filters).some(Boolean);
  }

  private filtersChanged(): boolean {
    return (
      this.search_query.trim() !== this.applied_filters.query ||
      this.provider_id.trim() !== this.applied_filters.provider_id ||
      this.url_path !== this.applied_filters.url_path ||
      this.status_filter.trim() !== this.applied_filters.status ||
      this.errors_only !== this.applied_filters.errors_only ||
      this.has_image_input !== this.applied_filters.has_image_input ||
      this.operation !== this.applied_filters.operation
    );
  }

  private providerOptions(): string[] {
    const providers = new Set(
      this.requests.flatMap((request) =>
        request.provider_id ? [request.provider_id] : [],
      ),
    );
    if (this.applied_filters.provider_id) {
      providers.add(this.applied_filters.provider_id);
    }
    return [...providers].sort();
  }

  private urlPathOptions(): RequestUrlPath[] {
    if (
      !this.url_path ||
      this.request_url_paths.some((option) => option.url_path === this.url_path)
    ) {
      return this.request_url_paths;
    }
    return [
      { url_path: this.url_path, request_count: 0 },
      ...this.request_url_paths,
    ];
  }

  private ensureSessionsLoaded(force = false): Promise<boolean> {
    if (this.sessions_loaded && !force) {
      return Promise.resolve(true);
    }
    if (this.session_list_load && !force) {
      return this.session_list_load;
    }
    this.session_list_controller?.abort();
    const controller = new AbortController();
    this.session_list_controller = controller;
    const load_id = ++this.session_list_load_id;
    this.sessions_loading = true;
    this.sessions_error = undefined;
    const load = this.loadSessions(controller, load_id);
    this.session_list_load = load;
    return load;
  }

  private async loadSessions(
    controller: AbortController,
    load_id: number,
  ): Promise<boolean> {
    try {
      const sessions = await readInspector<SessionSummary[]>(
        `/api/sessions?limit=${PAGE_LIMIT}`,
        controller.signal,
      );
      if (
        load_id !== this.session_list_load_id ||
        this.session_list_controller !== controller
      ) {
        return false;
      }
      this.sessions = sessions;
      this.sessions_loaded = true;
      if (this.selected_session) {
        this.selected_session =
          sessions.find(
            (session) =>
              session.session_id === this.selected_session?.session_id,
          ) ?? this.selected_session;
      }
      return true;
    } catch (error) {
      if (load_id === this.session_list_load_id && !isAbortError(error)) {
        this.sessions_error = errorMessage(error, "Unable to load sessions");
      }
      return false;
    } finally {
      if (
        load_id === this.session_list_load_id &&
        this.session_list_controller === controller
      ) {
        this.session_list_controller = undefined;
        this.session_list_load = undefined;
        this.sessions_loading = false;
      }
    }
  }

  private retrySessions() {
    const workflow_id = ++this.navigation_workflow_id;
    this.sessions_loaded = false;
    void this.retrySessionsAndRestore(workflow_id);
  }

  private async retrySessionsAndRestore(workflow_id: number) {
    const loaded = await this.ensureSessionsLoaded(true);
    if (
      !loaded ||
      workflow_id !== this.navigation_workflow_id ||
      this.active_view !== "sessions"
    ) {
      return;
    }
    const session_id =
      this.selected_session?.session_id ?? this.requested_session_id;
    if (session_id === undefined) {
      return;
    }
    const node_id =
      this.selected_session_node_id ?? this.requested_session_node_id;
    await this.loadSession(
      session_id,
      this.sessions.find((session) => session.session_id === session_id),
      this.selected_session_detail?.session.session_id === session_id,
      null,
      node_id,
    );
  }

  private async refreshSessions() {
    const workflow_id = this.navigation_workflow_id;
    const session_id =
      this.selected_session?.session_id ?? this.requested_session_id;
    const node_id = this.selected_session_node_id;
    const loaded = await this.ensureSessionsLoaded(true);
    const current_session_id =
      this.selected_session?.session_id ?? this.requested_session_id;
    if (
      loaded &&
      workflow_id === this.navigation_workflow_id &&
      session_id !== undefined &&
      current_session_id === session_id &&
      this.selected_session_node_id === node_id
    ) {
      await this.loadSession(
        session_id,
        this.sessions.find((session) => session.session_id === session_id),
        true,
        null,
        node_id,
      );
    }
  }

  private filteredSessions(): SessionSummary[] {
    const query = this.session_search_query.trim().toLocaleLowerCase();
    if (!query) {
      return this.sessions;
    }
    return this.sessions.filter((session) =>
      [
        session.session_id,
        session.model,
        session.provider_id,
        session.account_id,
        session.endpoint,
        session.status === null ? null : String(session.status),
      ].some((value) => value?.toLocaleLowerCase().includes(query)),
    );
  }

  private async loadSessionUsage(
    session_id: string,
    preserve: boolean,
  ): Promise<boolean> {
    this.session_usage_controller?.abort();
    const controller = new AbortController();
    this.session_usage_controller = controller;
    const load_id = ++this.session_usage_load_id;
    if (!preserve) {
      this.selected_session_usage = undefined;
    }
    this.session_usage_state = "loading";
    this.session_usage_error = undefined;
    try {
      const params = new URLSearchParams({ session_id });
      const usage = await readInspector<SessionUsage | null>(
        `/api/session-usage?${params.toString()}`,
        controller.signal,
      );
      if (
        load_id === this.session_usage_load_id &&
        this.session_usage_controller === controller
      ) {
        this.selected_session_usage = usage ?? undefined;
        this.session_usage_state = "ready";
        return true;
      }
      return false;
    } catch (error) {
      if (load_id === this.session_usage_load_id && !isAbortError(error)) {
        this.session_usage_state = "error";
        this.session_usage_error = errorMessage(
          error,
          "Unable to load session usage",
        );
      }
      return false;
    } finally {
      if (this.session_usage_controller === controller) {
        this.session_usage_controller = undefined;
      }
    }
  }

  private async loadSession(
    session_id: string,
    session: SessionSummary | undefined,
    preserve: boolean,
    history_mode: HistoryMode = "push",
    requested_node_id?: string,
    request_id?: string,
  ): Promise<boolean> {
    this.session_detail_controller?.abort();
    this.session_node_controller?.abort();
    const controller = new AbortController();
    this.session_detail_controller = controller;
    const load_id = ++this.session_detail_load_id;
    const node_load_id = ++this.session_node_load_id;
    this.requested_session_id = session_id;
    this.requested_session_node_id = requested_node_id;
    this.selected_session = session;
    if (!preserve) {
      this.selected_session_detail = undefined;
      this.selected_session_node_detail = undefined;
      this.selected_session_node_id = undefined;
      this.session_node_state = "idle";
      this.session_node_error = undefined;
    }
    void this.loadSessionUsage(session_id, preserve);
    this.session_detail_state = "loading";
    this.session_detail_error = undefined;
    if (history_mode) {
      this.syncUrl(history_mode);
    }
    try {
      const params = new URLSearchParams({ session_id, limit: "500" });
      const detail = await readInspector<SessionDetail>(
        `/api/session?${params.toString()}`,
        controller.signal,
      );
      if (
        load_id === this.session_detail_load_id &&
        this.session_detail_controller === controller
      ) {
        this.selected_session = detail.session;
        this.selected_session_detail = detail;
        this.sessions = this.sessions.map((candidate) =>
          candidate.session_id === detail.session.session_id
            ? detail.session
            : candidate,
        );
        this.session_detail_state = "ready";
        if (node_load_id !== this.session_node_load_id) {
          return true;
        }
        const selected_node =
          requested_node_id ??
          (request_id
            ? detail.nodes.find((node) => node.request_id === request_id)
            : undefined);
        if (selected_node) {
          // A linked request is positioned after its messages give the
          // session pane its final height.
          await this.loadSessionNode(selected_node, false, "replace");
        } else {
          this.selected_session_node_id = undefined;
          this.selected_session_node_detail = undefined;
          this.session_node_state = "idle";
          this.syncUrl("replace");
        }
        return true;
      }
      return false;
    } catch (error) {
      if (load_id === this.session_detail_load_id && !isAbortError(error)) {
        this.session_detail_state = "error";
        this.session_detail_error = errorMessage(
          error,
          "Unable to load semantic session",
        );
      }
      return false;
    } finally {
      if (this.session_detail_controller === controller) {
        this.session_detail_controller = undefined;
      }
    }
  }

  private async loadSessionNode(
    node: SessionNodeSummary | string,
    preserve: boolean,
    history_mode: HistoryMode = "push",
  ): Promise<boolean> {
    const session_id =
      this.selected_session?.session_id ?? this.requested_session_id;
    if (session_id === undefined) {
      return false;
    }
    this.session_node_controller?.abort();
    const controller = new AbortController();
    this.session_node_controller = controller;
    const load_id = ++this.session_node_load_id;
    const node_id = typeof node === "string" ? node : node.node_id;
    this.requested_session_node_id = node_id;
    this.selected_session_node_id = node_id;
    if (!preserve) {
      this.selected_session_node_detail = undefined;
    }
    this.session_node_state = "loading";
    this.session_node_error = undefined;
    if (history_mode) {
      this.syncUrl(history_mode);
    }
    try {
      const params = new URLSearchParams({ session_id, node_id });
      const detail = await readInspector<SessionNodeDetail>(
        `/api/session-node?${params.toString()}`,
        controller.signal,
      );
      if (
        load_id === this.session_node_load_id &&
        this.session_node_controller === controller
      ) {
        this.selected_session_node_detail = detail;
        this.session_node_state = "ready";
        this.syncUrl("replace");
        return true;
      }
      return false;
    } catch (error) {
      if (load_id === this.session_node_load_id && !isAbortError(error)) {
        this.session_node_state = "error";
        this.session_node_error = errorMessage(
          error,
          "Unable to load semantic node content",
        );
      }
      return false;
    } finally {
      if (this.session_node_controller === controller) {
        this.session_node_controller = undefined;
      }
    }
  }

  private async selectSession(session: SessionSummary) {
    const workflow_id = ++this.navigation_workflow_id;
    const loaded = await this.loadSession(
      session.session_id,
      session,
      false,
      "push",
    );
    if (
      !loaded ||
      workflow_id !== this.navigation_workflow_id ||
      this.active_view !== "sessions" ||
      this.selected_session_detail?.session.session_id !== session.session_id ||
      !this.singlePane
    ) {
      return;
    }

    await this.updateComplete;
    const detail_view = this.renderRoot.querySelector<LitElement>(
      "session-detail-view",
    );
    await detail_view?.updateComplete;
    if (
      workflow_id === this.navigation_workflow_id &&
      this.active_view === "sessions" &&
      this.selected_session_detail?.session.session_id === session.session_id
    ) {
      detail_view
        ?.querySelector<HTMLButtonElement>(".mobile-back-button")
        ?.focus();
    }
  }

  private collapseSessionNode(history_mode: HistoryMode = "push") {
    this.session_node_controller?.abort();
    this.session_node_controller = undefined;
    ++this.session_node_load_id;
    this.requested_session_node_id = undefined;
    this.selected_session_node_id = undefined;
    this.selected_session_node_detail = undefined;
    this.session_node_state = "idle";
    this.session_node_error = undefined;
    if (history_mode) {
      this.syncUrl(history_mode);
    }
  }

  private selectSessionNode(node: SessionNodeSummary) {
    if (node.node_id === this.selected_session_node_id) {
      this.collapseSessionNode();
      return;
    }
    void this.loadSessionNode(node, false, "push");
  }

  private retrySessionDetail() {
    const session_id =
      this.selected_session?.session_id ?? this.requested_session_id;
    if (session_id !== undefined) {
      void this.loadSession(
        session_id,
        this.selected_session,
        Boolean(this.selected_session_detail),
        null,
        this.selected_session_node_id ?? this.requested_session_node_id,
      );
    }
  }

  private retrySessionUsage() {
    const session_id =
      this.selected_session?.session_id ?? this.requested_session_id;
    if (session_id !== undefined) {
      void this.loadSessionUsage(
        session_id,
        Boolean(this.selected_session_usage),
      );
    }
  }

  private retrySessionNode() {
    const node = this.selected_session_detail?.nodes.find(
      (candidate) => candidate.node_id === this.selected_session_node_id,
    );
    if (node ?? this.selected_session_node_id) {
      void this.loadSessionNode(
        node ?? this.selected_session_node_id!,
        Boolean(this.selected_session_node_detail),
        null,
      );
    }
  }

  private async openSession(session_id: string) {
    const workflow_id = ++this.navigation_workflow_id;
    const request_id = this.selected_request_id;
    this.setActiveView("sessions", false, null);
    await this.ensureSessionsLoaded();
    if (workflow_id !== this.navigation_workflow_id) return;
    const session = this.sessions.find(
      (candidate) => candidate.session_id === session_id,
    );
    const loaded = await this.loadSession(
      session_id,
      session,
      false,
      "push",
      undefined,
      request_id,
    );
    if (!loaded || !this.selected_session_node_id) return;
    await this.updateComplete;
    const session_view = this.renderRoot.querySelector<LitElement>(
      "session-detail-view",
    );
    await session_view?.updateComplete;
    if (workflow_id !== this.navigation_workflow_id) return;
    const node = session_view?.querySelector<HTMLElement>(
      ".session-node-trigger[aria-expanded=true]",
    );
    // scrollIntoView also moves the outer application toolbar in WebKit.
    const pane = node?.closest(".detail-pane");
    if (!node || !pane) return;
    pane.scrollTop +=
      node.getBoundingClientRect().top - pane.getBoundingClientRect().top - 12;
  }

  private async openRequestFromSession(node: SessionNodeSummary) {
    ++this.navigation_workflow_id;
    this.setActiveView("requests", false, null);
    this.setRequestFilters(emptyFilters());
    this.selected_day = requestDay(node.ts);
    this.resetRequestSelection();
    void this.loadRequestDays();
    void this.loadRequestUrlPaths(this.selected_day);
    void this.loadRequests();
    const loaded = await this.loadRequestDetail(
      this.selected_day,
      node.request_id,
      undefined,
      undefined,
      false,
      "push",
    );
    if (
      !loaded &&
      this.request_detail_state === "error" &&
      this.request_detail_error === "request not found"
    ) {
      this.request_detail_error =
        "Request history is unavailable; semantic session data is still retained.";
    }
  }

  private async loadRequestsView(): Promise<boolean> {
    void this.loadRequestDays();
    if (this.selected_day) {
      void this.loadRequestUrlPaths(this.selected_day);
      return this.loadRequests();
    }
    const loaded = await this.loadLatestRequests();
    if (loaded && this.selected_day) {
      void this.loadRequestUrlPaths(this.selected_day);
      if (this.hasAppliedFilters()) {
        return this.loadRequests();
      }
    }
    return loaded;
  }

  private setActiveView(
    active_view: ViewName,
    load_view = true,
    history_mode: HistoryMode = "push",
  ) {
    if (history_mode === "push") {
      ++this.navigation_workflow_id;
    }
    this.active_view = active_view;
    if (history_mode) {
      this.syncUrl(history_mode);
    }
    if (!load_view) {
      return;
    }
    if (active_view === "sessions") {
      void this.ensureSessionsLoaded();
    } else if (this.request_list_state === "idle") {
      void this.loadRequestsView();
    }
  }

  private setTimezone(timezone: TimezoneMode) {
    this.timezone = timezone;
    this.syncUrl("push");
  }

  private setDetailTab(tab: DetailTab) {
    this.active_detail_tab = tab;
    this.syncUrl("push");
  }

  private toggleFilters() {
    if (
      this.filters_open &&
      this.renderRoot
        .querySelector<HTMLInputElement>(".status-filter")
        ?.reportValidity() === false
    ) {
      return;
    }
    this.filters_open = !this.filters_open;
  }

  private toggleErrors(event: MouseEvent) {
    const form = (event.currentTarget as HTMLButtonElement).form;
    if (!form?.reportValidity()) return;
    this.errors_only = !this.errors_only;
    form.requestSubmit();
  }

  private changeOperation(event: Event) {
    const select = event.currentTarget as HTMLSelectElement;
    const { form, value } = select;
    if (!form?.reportValidity()) {
      select.value = this.operation ?? "";
      return;
    }
    this.operation = requestOperation(value);
    form.requestSubmit();
  }

  private jumpToRequest(request: RequestSummary, focus_row = false) {
    void this.selectRequest(request);
    this.revealRequest(request, focus_row);
  }

  private revealRequest(request: RequestSummary, focus_row = false) {
    const row = this.renderRoot.querySelector<HTMLButtonElement>(
      `request-list [data-request-key="${CSS.escape(requestKey(request))}"]`,
    );
    if (focus_row) row?.focus({ preventScroll: true });
    row?.scrollIntoView({ block: "nearest" });
  }

  private timelineKeydown(event: KeyboardEvent) {
    const toolbar = event.currentTarget as HTMLElement;
    const buttons = [
      ...toolbar.querySelectorAll<HTMLButtonElement>("button:enabled"),
    ];
    const index = buttons.indexOf(event.target as HTMLButtonElement);
    if (index < 0) return;
    const next = new Map([
      ["ArrowLeft", index - 1],
      ["ArrowRight", index + 1],
      ["Home", 0],
      ["End", buttons.length - 1],
    ]).get(event.key);
    if (next === undefined) return;
    event.preventDefault();
    buttons[next]?.focus();
  }

  private renderTimeline(timeline: ReturnType<typeof requestTimeline>) {
    if (!timeline) return nothing;
    const { first, last, buckets, peak } = timeline;
    const time = (ts: number) => formatTimestamp(ts, this.timezone, true);
    const tab_stop =
      buckets.find((bucket) => bucket.selected) ?? buckets.at(-1);
    return html`
      <section class="timeline" aria-label="Loaded request activity">
        <div
          class="timeline-bars"
          role="toolbar"
          aria-label="Jump to a request by time"
          @keydown=${this.timelineKeydown}
        >
          ${buckets.map((bucket) => {
            const { target, count, errors, selected } = bucket;
            const label = target
              ? `${count} ${count === 1 ? "request" : "requests"} · ${errors} ${errors === 1 ? "error" : "errors"} · Open ${errors ? "error" : "request"} at ${time(target.ts)}`
              : "No requests";
            return html`<button
              type="button"
              ?disabled=${!target}
              aria-label=${label}
              title=${label}
              aria-current=${selected ? "true" : "false"}
              tabindex=${tab_stop === bucket ? 0 : -1}
              @click=${() => target && this.jumpToRequest(target)}
            >
              <span style="height:${(count / peak) * 100}%"
                >${errors ? html`<i style="height:${(errors / count) * 100}%"></i>` : nothing}</span
              >
            </button>`;
          })}
        </div>
        <time title=${formatTimestamp(first, this.timezone)}
          >${time(first)}</time
        >
        <time title=${formatTimestamp(last, this.timezone)}>${time(last)}</time>
      </section>
    `;
  }

  private renderDayPicker() {
    const days = this.pickerDays();
    const previous_day = this.adjacentAvailableDay(-1);
    const next_day = this.adjacentAvailableDay(1);
    return html`
      <div class="day-control">
        <div class="day-navigation">
          <button
            type="button"
            class="icon-button"
            title="Previous available day"
            aria-label="Previous available day"
            ?disabled=${!previous_day}
            @click=${() => previous_day && this.selectDay(previous_day)}
          >
            <span class="chevron-left" aria-hidden="true"></span>
          </button>
          <select
            aria-label="Request date (UTC)"
            ?disabled=${days.length === 0}
            @change=${(event: Event) => this.selectDay((event.target as HTMLSelectElement).value)}
          >
            ${
              this.selected_day
                ? nothing
                : html`<option value="" .selected=${true}>
                    ${this.request_days_loading ? "Finding dates…" : "Choose date"}
                  </option>`
            }
            ${days.map(
              (request_day) => html`
                <option
                  value=${request_day.day}
                  .selected=${request_day.day === this.selected_day}
                  ?disabled=${request_day.state !== "available"}
                >
                  ${request_day.day}${request_day.state === "empty" ? " · empty" : request_day.state === "unavailable" ? " · unavailable" : ""}
                </option>
              `,
            )}
          </select>
          <button
            type="button"
            class="icon-button"
            title="Next available day"
            aria-label="Next available day"
            ?disabled=${!next_day}
            @click=${() => next_day && this.selectDay(next_day)}
          >
            <span class="chevron-right" aria-hidden="true"></span>
          </button>
        </div>
        <span title="Request databases are grouped by UTC date">UTC day</span>
      </div>
    `;
  }

  private renderRequestToolbar() {
    const has_day = Boolean(this.selected_day);
    const { provider_id, url_path, status, has_image_input } =
      this.applied_filters;
    const filter_count = [
      provider_id,
      url_path,
      status,
      has_image_input,
    ].filter(Boolean).length;
    return html`
      <form
        class="request-toolbar"
        aria-label="Request filters"
        @submit=${this.submitFilters}
      >
        ${this.renderDayPicker()}
        <div class="toolbar-primary">
          <label class="search-field">
            <span class="visually-hidden">Search requests</span>
            <span class="search-icon" aria-hidden="true"></span>
            <input
              type="search"
              .value=${this.search_query}
              ?disabled=${!has_day}
              placeholder="Search requests…"
              title="Search by request, session or model"
              @input=${(event: Event) => (this.search_query = (event.target as HTMLInputElement).value)}
            />
          </label>
          <button
            type="button"
            class="secondary-button filter-toggle"
            aria-label="Filters"
            title="Filter by provider, URL path, status and image input"
            aria-controls="request-filters image-input-filter"
            aria-expanded=${String(this.filters_open)}
            ?disabled=${!has_day}
            @click=${this.toggleFilters}
          >
            <svg
              width="14"
              height="14"
              viewBox="0 0 20 20"
              fill="none"
              stroke="currentColor"
              stroke-width="1.5"
              stroke-linecap="round"
              aria-hidden="true"
            >
              <path d="M2 6h4m4 0h8M2 14h9m4 0h3"></path>
              <circle cx="8" cy="6" r="2"></circle>
              <circle cx="13" cy="14" r="2"></circle>
            </svg>
            ${filter_count ? html`<span class="filter-count">${filter_count}</span>` : nothing}
          </button>
        </div>
        <div
          id="request-filters"
          class="filter-bar"
          ?hidden=${!this.filters_open}
        >
          <label>
            <span>Provider</span>
            <input
              list="provider-options"
              .value=${this.provider_id}
              ?disabled=${!has_day}
              placeholder="Any provider"
              @input=${(event: Event) => (this.provider_id = (event.target as HTMLInputElement).value)}
            />
            <datalist id="provider-options">
              ${this.providerOptions().map((provider_id) => html`<option value=${provider_id}></option>`)}
            </datalist>
          </label>
          <label>
            <span>URL path</span>
            <select
              class="url-path-filter"
              ?disabled=${!has_day || this.request_url_paths_loading}
              @change=${(event: Event) => (this.url_path = (event.target as HTMLSelectElement).value)}
            >
              <option value="" .selected=${!this.url_path}>
                ${this.request_url_paths_loading ? "Loading URL paths…" : "Any URL path"}
              </option>
              ${this.urlPathOptions().map(
                (option) => html`
                  <option
                    value=${option.url_path}
                    .selected=${option.url_path === this.url_path}
                  >
                    ${option.url_path}${option.request_count ? ` · ${option.request_count.toLocaleString()}` : ""}
                  </option>
                `,
              )}
            </select>
          </label>
          <label>
            <span>HTTP status</span>
            <input
              class="status-filter"
              type="number"
              min="100"
              max="599"
              step="1"
              .value=${this.status_filter}
              ?disabled=${!has_day}
              placeholder="Any status"
              @input=${(event: Event) => (this.status_filter = (event.target as HTMLInputElement).value)}
            />
          </label>
        </div>
        <label
          id="image-input-filter"
          class="image-input-filter"
          title="Only images supplied in the current request, including tool results"
          ?hidden=${!this.filters_open && !has_image_input && !this.has_image_input}
        >
          <input
            type="checkbox"
            ?disabled=${!has_day}
            .checked=${this.has_image_input}
            @change=${(event: Event) => (this.has_image_input = (event.target as HTMLInputElement).checked)}
          />
          Has image input
        </label>
        <div
          class="filter-actions"
          ?hidden=${!this.filtersChanged() && !this.hasAppliedFilters()}
        >
          <button type="button" class="text-button" @click=${this.clearFilters}>
            Clear all
          </button>
          <button
            type="submit"
            class="primary-button request-filter-submit"
            aria-label="Apply request filters"
            ?disabled=${!has_day || !this.filtersChanged()}
          >
            Apply
          </button>
        </div>
        ${this.request_days_error ? html`<p class="toolbar-warning" role="status">Request dates: ${this.request_days_error}</p>` : nothing}
        ${this.request_url_paths_error ? html`<p class="toolbar-warning" role="status">URL paths: ${this.request_url_paths_error}</p>` : nothing}
        ${guard(
          [
            this.requests,
            this.selectedKey,
            this.timezone,
            this.errors_only,
            this.operation,
            has_day,
          ],
          () => {
            const timeline = requestTimeline(this.requests, this.selectedKey);
            const errors =
              timeline?.errors ??
              this.requests.filter(
                (row) => requestOutcome(row).tone === "error",
              ).length;
            return html`
              <div class="timeline-summary">
                <strong>${this.requests.length.toLocaleString()} loaded</strong>
                <select
                  class="operation-filter"
                  aria-label="Request type"
                  ?data-active=${!!this.operation}
                  ?disabled=${!has_day}
                  @change=${this.changeOperation}
                >
                  <option value="" .selected=${!this.operation}>
                    All types
                  </option>
                  ${requestFamilies.map(
                    ({ value, label }) => html`
                      <option
                        value=${value}
                        .selected=${this.operation === value}
                      >
                        ${label}
                      </option>
                    `,
                  )}
                </select>
                <button
                  type="button"
                  class="errors-filter"
                  aria-label="Errors only"
                  title="Show only failed requests"
                  aria-pressed=${String(this.errors_only)}
                  ?disabled=${!has_day}
                  @click=${this.toggleErrors}
                >
                  <span aria-hidden="true"
                    >${this.errors_only ? "✓" : "!"}</span
                  >
                  ${errors.toLocaleString()}
                  ${errors === 1 ? "error" : "errors"}
                </button>
              </div>
              ${this.renderTimeline(timeline)}
            `;
          },
        )}
      </form>
    `;
  }

  private renderRequestSidebar() {
    const has_content = this.requests.length > 0;
    return html`
      <div
        class="list-pane"
        aria-busy=${String(this.request_list_state === "loading")}
      >
        ${
          this.request_list_state === "loading"
            ? html`
                <div class="inline-state" role="status">
                  <span class="spinner" aria-hidden="true"></span
                  >${has_content ? "Refreshing requests…" : "Loading requests…"}
                </div>
              `
            : nothing
        }
        ${
          this.request_list_state === "error"
            ? html`
                <div class="inline-error" role="alert">
                  <span>${this.request_list_error}</span>
                  <button
                    type="button"
                    @click=${() => void this.loadRequestsView()}
                  >
                    Retry
                  </button>
                </div>
              `
            : nothing
        }
        ${
          has_content
            ? html`
                <request-list
                  .requests=${this.requests}
                  .selected_key=${this.selectedKey}
                  .timezone=${this.timezone}
                  @request-select=${(event: Event) => void this.selectRequest(eventDetail<RequestSummary>(event))}
                ></request-list>
              `
            : this.request_list_state === "ready"
              ? this.hasAppliedFilters()
                ? html`<div class="empty">
                    <strong>No matching requests</strong>
                    <button
                      type="button"
                      class="text-button"
                      @click=${this.clearFilters}
                    >
                      Clear filters
                    </button>
                  </div>`
                : html`<div class="empty">
                    <strong
                      >${this.selected_day ? "No requests on this date" : "No recorded requests yet"}</strong
                    >
                    <span
                      >${this.selected_day ? "Choose another date to see its requests." : "Requests will appear here as the gateway records them."}</span
                    >
                  </div>`
              : this.request_list_state === "idle"
                ? html`<p class="empty">Choose an available request day.</p>`
                : nothing
        }
        ${
          this.load_more_error
            ? html`
                <div class="inline-error load-more-error" role="alert">
                  <span>${this.load_more_error}</span>
                  <button
                    type="button"
                    @click=${() => void this.loadRequests(true)}
                  >
                    Retry
                  </button>
                </div>
              `
            : nothing
        }
        ${
          this.next_cursor && has_content
            ? html`
                <div class="list-footer">
                  <button
                    type="button"
                    class="secondary-button"
                    ?disabled=${this.loading_more}
                    @click=${() => void this.loadRequests(true)}
                  >
                    ${this.loading_more ? "Loading…" : "Load more"}
                  </button>
                </div>
              `
            : nothing
        }
      </div>
    `;
  }

  private renderSessionsSidebar() {
    const sessions = this.filteredSessions();
    const has_content = this.sessions.length > 0;
    return html`
      <div class="list-pane" aria-busy=${String(this.sessions_loading)}>
        <header class="list-pane-header">
          <strong>Recent sessions</strong>
          ${has_content ? html`<span>${this.session_search_query ? `${sessions.length.toLocaleString()} of ` : ""}${this.sessions.length.toLocaleString()}</span>` : nothing}
        </header>
        ${
          this.sessions_loading
            ? html`
                <div class="inline-state" role="status">
                  <span class="spinner" aria-hidden="true"></span
                  >${has_content ? "Refreshing sessions…" : "Loading sessions…"}
                </div>
              `
            : nothing
        }
        ${
          this.sessions_error
            ? html`
                <div class="inline-error" role="alert">
                  <span>${this.sessions_error}</span>
                  <button type="button" @click=${this.retrySessions}>
                    Retry
                  </button>
                </div>
              `
            : nothing
        }
        ${
          sessions.length > 0
            ? html`
                <session-list
                  .sessions=${sessions}
                  .selected_session_id=${this.selected_session?.session_id ?? this.requested_session_id}
                  .timezone=${this.timezone}
                  @session-select=${(event: Event) => void this.selectSession(eventDetail<SessionSummary>(event))}
                ></session-list>
              `
            : this.sessions_loaded && this.session_search_query
              ? html`<div class="empty">
                  <strong>No matching sessions</strong>
                  <button
                    type="button"
                    class="text-button"
                    @click=${() => (this.session_search_query = "")}
                  >
                    Clear search
                  </button>
                </div>`
              : this.sessions_loaded
                ? html`
                    <div class="empty">
                      <strong>No sessions recorded yet</strong>
                      <span
                        >Sessions appear here when session persistence is
                        enabled.</span
                      >
                    </div>
                  `
                : nothing
        }
        ${
          this.sessions.length === PAGE_LIMIT && !this.session_search_query
            ? html`<p class="end-of-list">Latest ${PAGE_LIMIT} sessions</p>`
            : nothing
        }
      </div>
    `;
  }

  private renderSessionDetail() {
    return html`
      <session-detail-view
        .detail=${this.selected_session_detail}
        .node_detail=${this.selected_session_node_detail}
        .usage=${this.selected_session_usage}
        .state=${this.session_detail_state}
        .error_message=${this.session_detail_error}
        .usage_state=${this.session_usage_state}
        .usage_error_message=${this.session_usage_error}
        .node_state=${this.session_node_state}
        .node_error_message=${this.session_node_error}
        .selected_node_id=${this.selected_session_node_id}
        .timezone=${this.timezone}
        @session-close=${() => void this.closeSessionDetail()}
        @session-retry=${this.retrySessionDetail}
        @session-usage-retry=${this.retrySessionUsage}
        @session-node-retry=${this.retrySessionNode}
        @session-node-select=${(event: Event) => this.selectSessionNode(eventDetail<SessionNodeSummary>(event))}
        @open-request=${(event: Event) => void this.openRequestFromSession(eventDetail<SessionNodeSummary>(event))}
      ></session-detail-view>
    `;
  }

  private renderSessionToolbar() {
    return html`
      <section class="session-toolbar" aria-label="Session filter">
        <label class="session-search-field">
          <span class="visually-hidden">Filter recent sessions</span>
          <span class="search-icon" aria-hidden="true"></span>
          <input
            type="search"
            .value=${this.session_search_query}
            placeholder="Filter session, model, provider…"
            @input=${(event: Event) => (this.session_search_query = (event.target as HTMLInputElement).value)}
          />
        </label>
      </section>
    `;
  }

  private renderHeader() {
    const requests_view = this.active_view === "requests";
    const title = requests_view ? "Refresh requests" : "Refresh sessions";
    return html`
      <header class="activity-header">
        <nav class="view-navigation" aria-label="Investigation history">
          <button
            type="button"
            aria-current=${requests_view ? "page" : "false"}
            @click=${() => this.setActiveView("requests")}
          >
            Requests
          </button>
          <button
            type="button"
            aria-current=${requests_view ? "false" : "page"}
            @click=${() => this.setActiveView("sessions")}
          >
            Sessions
          </button>
        </nav>
        <div class="activity-tools">
          <button
            type="button"
            class="icon-button refresh-button"
            aria-label=${title}
            title=${title}
            ?disabled=${requests_view ? this.request_list_state === "loading" : this.sessions_loading}
            @click=${() => (requests_view ? void this.loadRequestsView() : void this.refreshSessions())}
          >
            <span aria-hidden="true">↻</span>
          </button>
        </div>
      </header>
    `;
  }

  private renderEmptyDetail() {
    if (this.request_list_state === "loading") {
      return html`<div class="detail-state" role="status">
        <span class="spinner" aria-hidden="true"></span>
        Reading request history…
      </div>`;
    }
    const failed = this.request_list_state === "error";
    return html`<div class="detail-state idle-state">
      <span class="detail-mark" aria-hidden="true"></span>
      <strong
        >${failed ? "Request history unavailable" : "No exchange selected"}</strong
      >
      <p>
        ${
          failed
            ? "Try refreshing requests or choose another date."
            : this.hasAppliedFilters() || this.selected_day
              ? "Change the date or filters to find a request."
              : "Send a request through the gateway to inspect it here."
        }
      </p>
    </div>`;
  }

  render() {
    const has_selection =
      this.active_view === "requests"
        ? Boolean(this.selected_request_id)
        : this.requested_session_id !== undefined;
    return html`
      <section class="viewer-grid ${has_selection ? "has-selection" : ""}">
        <aside
          class="sidebar"
          aria-label=${this.active_view === "requests" ? "Request list" : "Session list"}
        >
          ${this.renderHeader()}
          <div class="list-controls">
            ${this.active_view === "requests" ? this.renderRequestToolbar() : this.renderSessionToolbar()}
          </div>
          <div class="history-scroll">
            ${this.active_view === "requests" ? this.renderRequestSidebar() : this.renderSessionsSidebar()}
          </div>
          <div class="list-settings">
            <span>Newest first</span>
            <div
              class="timezone-toggle"
              role="group"
              aria-label="Timestamp timezone"
              title="Change how timestamps are displayed"
            >
              <button
                type="button"
                aria-pressed=${String(this.timezone === "local")}
                @click=${() => this.setTimezone("local")}
              >
                Local time
              </button>
              <button
                type="button"
                aria-pressed=${String(this.timezone === "utc")}
                @click=${() => this.setTimezone("utc")}
              >
                UTC
              </button>
            </div>
          </div>
        </aside>
        <article
          class="detail-pane"
          aria-label=${this.active_view === "sessions" ? "Session detail" : has_selection ? "Request detail" : "Request summary"}
        >
          ${
            this.active_view === "sessions"
              ? this.renderSessionDetail()
              : !has_selection
                ? !this.requests.length
                  ? this.renderEmptyDetail()
                  : guard([this.requests, this.timezone], () =>
                      renderRequestSnapshot(
                        this.requests,
                        this.timezone,
                        (request) => this.jumpToRequest(request, true),
                      ),
                    )
                : html`
                    <request-detail-view
                      .detail=${this.selected_request_detail}
                      .summary=${this.selected_request}
                      .state=${this.request_detail_state}
                      .error_message=${this.request_detail_error}
                      .active_tab=${this.active_detail_tab}
                      .timezone=${this.timezone}
                      @detail-retry=${this.retryRequestDetail}
                      @detail-close=${() => void this.closeRequestDetail()}
                      @detail-tab-change=${(event: Event) => this.setDetailTab(eventDetail<DetailTab>(event))}
                      @open-session=${(event: Event) => void this.openSession(eventDetail<string>(event))}
                    ></request-detail-view>
                  `
          }
        </article>
      </section>
    `;
  }
}

customElements.define("inspect-app", InspectApp);
