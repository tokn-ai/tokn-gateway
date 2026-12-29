import { getCurrentWindow } from "@tauri-apps/api/window";
import { invoke as nativeInvoke } from "@tauri-apps/api/core";
import type {
  AccountProvider,
  AccountProbe,
  AccountImport,
  AccountEdit,
  LoginTicket,
  GatewayStatus,
  GatewayConfiguration,
  GatewayRuntime,
  TrendDay,
  OperationBreakdown,
  StorageSummary,
  RecordedRequest,
  LiveSnapshot,
  ConfigDocument,
  ConfigEdit,
  ConfigSection,
  AccountSnapshot,
  UsageSummary,
  InspectQuery,
  TranscriptionActivity,
} from "./types";
export const browser = import.meta.env.MODE === "control";

type Arguments = Record<string, unknown>;

async function post<T>(path: string, request: Arguments): Promise<T> {
  const response = await fetch(path, {
    method: "POST",
    credentials: "omit",
    redirect: "error",
    headers: { "Content-Type": "application/json", "X-Tokn-Admin": "control" },
    body: JSON.stringify(request),
  });
  if (!response.headers.get("Content-Type")?.startsWith("application/json")) {
    throw new Error(
      `Gateway control request failed (HTTP ${response.status}).`,
    );
  }
  const result = await response.json();
  if (!response.ok) throw result;
  return result;
}

function invoke<T>(command: string, args?: Arguments) {
  const request = { command, ...args };
  return browser
    ? post<T>("/admin/control", request)
    : nativeInvoke<T>("control", { request });
}

// Process ownership and reload coordination belong to each host.
function gateway<T>(command: string, args?: Arguments) {
  return browser
    ? post<T>("/admin/control/gateway", { command, ...args })
    : nativeInvoke<T>(command, args);
}

export const api = {
  setTheme: (theme: "light" | "dark" | null) =>
    browser ? Promise.resolve() : getCurrentWindow().setTheme(theme),
  status: () => gateway<GatewayStatus>("gateway_status"),
  gatewayConfiguration: () =>
    invoke<GatewayConfiguration>("read_gateway_configuration"),
  runtimeStatus: (options?: { include_persistence: boolean }) =>
    invoke<GatewayRuntime | null>("gateway_runtime_status", options),
  start: () => gateway<void>("start_gateway"),
  stop: () => gateway<void>("stop_gateway"),
  reload: () => gateway<string>("reload_gateway"),
  readConfiguration: () => invoke<ConfigDocument>("read_configuration"),
  validateConfiguration: (revision: string, edits: ConfigEdit[]) =>
    invoke<void>("validate_configuration", { revision, edits }),
  saveConfiguration: (revision: string, edits: ConfigEdit[]) =>
    invoke<ConfigDocument>("save_configuration", { revision, edits }),
  applyConfiguration: (revision: string) =>
    gateway<string>("apply_configuration", { revision }),
  inspectConfigurationSection: (section: string, toml: string) =>
    invoke<ConfigSection>("inspect_configuration_section", { section, toml }),
  editConfigurationField: (
    section: string,
    toml: string,
    path: string[],
    value: string,
  ) =>
    invoke<ConfigSection>("edit_configuration_field", {
      section,
      toml,
      path,
      value,
    }),
  accountProviders: () => invoke<AccountProvider[]>("account_providers"),
  editAccount: (revision: string, edit: AccountEdit) =>
    invoke<AccountSnapshot>("edit_account", { revision, edit }),
  probeAccount: (id: string, force = false) =>
    invoke<AccountProbe>("probe_account", { id, force }),
  importAccount: (request: AccountImport) =>
    invoke<void>("import_account", { request }),
  beginAccountLogin: (id: string, provider: string) =>
    invoke<LoginTicket>("begin_account_login", { id, provider }),
  completeAccountLogin: (login_id: string) =>
    invoke<void>("complete_account_login", { login_id }),
  cancelAccountLogin: (login_id: string) =>
    invoke<void>("cancel_account_login", { login_id }),
  accounts: () => invoke<AccountSnapshot>("list_accounts"),
  usage: () => invoke<UsageSummary[]>("read_usage"),
  trendsPeriod: (end_day: string, days: number) =>
    invoke<TrendDay[]>("read_trends_period", { end_day, days }),
  operationBreakdown: (day: string, cursor: string) =>
    invoke<OperationBreakdown>("read_operation_breakdown", { day, cursor }),
  transcriptionActivity: (day: string) =>
    invoke<TranscriptionActivity>("read_transcription_activity", { day }),
  storageSummary: () => invoke<StorageSummary>("read_storage_summary"),
  recentRequests: (active_starts_ms: number[]) =>
    invoke<RecordedRequest[]>("read_recent_requests", { active_starts_ms }),
  liveRequests: () => invoke<LiveSnapshot | null>("read_live_requests"),
  inspect: <T>(query: InspectQuery) => invoke<T>("inspect_query", { query }),
};
