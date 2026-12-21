import { getCurrentWindow } from "@tauri-apps/api/window";
import { invoke } from "@tauri-apps/api/core";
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
  AccountSummary,
  UsageSummary,
  InspectQuery,
  TranscriptionActivity,
} from "./types";
export const api = {
  setTheme: (theme: "light" | "dark" | null) =>
    getCurrentWindow().setTheme(theme),
  status: () => invoke<GatewayStatus>("gateway_status"),
  gatewayConfiguration: () =>
    invoke<GatewayConfiguration>("read_gateway_configuration"),
  runtimeStatus: (options?: { include_persistence: boolean }) =>
    invoke<GatewayRuntime | null>("gateway_runtime_status", options),
  start: () => invoke<void>("start_gateway"),
  stop: () => invoke<void>("stop_gateway"),
  reload: () => invoke<string>("reload_gateway"),
  readConfiguration: () => invoke<ConfigDocument>("read_configuration"),
  validateConfiguration: (revision: string, edits: ConfigEdit[]) =>
    invoke<void>("validate_configuration", { revision, edits }),
  saveConfiguration: (revision: string, edits: ConfigEdit[]) =>
    invoke<ConfigDocument>("save_configuration", { revision, edits }),
  applyConfiguration: (revision: string) =>
    invoke<string>("apply_configuration", { revision }),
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
  editAccount: (edit: AccountEdit) => invoke<void>("edit_account", { edit }),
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
  accounts: () => invoke<AccountSummary[]>("list_accounts"),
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
