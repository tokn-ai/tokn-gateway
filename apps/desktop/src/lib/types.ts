export type ThemePreference = "system" | "light" | "dark";

export type ConfigurationStatus =
  | "current"
  | "pending"
  | "waiting_for_worker"
  | "invalid"
  | "restart_required"
  | "unreadable"
  | "unconfirmed";

export interface GatewayStatus {
  configuration?: ConfigurationStatus;
  version?: string;
  state: string;
  ownership: string;
  address: string;
  pid: number | null;
  last_error: string | null;
}
export interface GatewayConfiguration {
  config_path: string;
  listeners: GatewayListener[];
}
export interface GatewayListener {
  id: string;
  kind: "llm_api" | "forward_proxy";
  address: string;
  client_auth: "none" | "local_keys";
}
export interface GatewayRuntime {
  frontend_pid: number;
  main_worker_id: string | null;
  workers: GatewayWorker[];
}
export interface GatewayWorker {
  worker_id: string;
  version: string | null;
  state: "current" | "stale" | "exiting";
  weight: number;
  in_flight: number;
  persistence: PersistenceStatus | null;
}
export interface PersistenceStatus {
  queue_depth: number;
  oldest_pending_ms: number;
  last_write_ms: number | null;
  write_failures: number;
  pending_bodies: number;
}
export interface DailyActivity {
  day: string;
  requests: number;
  input_tokens: number | null;
  output_tokens: number | null;
  cached_tokens: number | null;
  total_tokens: number | null;
  image_usage?: ImageActivity;
}
export interface TrendDay extends DailyActivity {
  models: TrendModel[];
  approval?: OperationActivity | null;
  web?: OperationActivity | null;
  operation_cursor?: string;
}
export interface OperationBreakdown {
  accepted: number;
  rejected: number;
  queries: number;
  fetches: number;
  web_classified: number;
}
export interface OperationActivity {
  requests: number;
  failed: number;
  latency_ms: number[];
  total_tokens?: number | null;
}
export interface TrendModel {
  model: string;
  providers: string[];
  requests: number;
  input_tokens: number | null;
  output_tokens: number | null;
  cached_tokens: number | null;
  total_tokens: number | null;
}
export interface ImageActivity {
  requests: number;
  edits: number;
  generations: number;
  variations: number;
  inputs: number;
  breakdown_reports: number;
  recovered: number;
  total_tokens: number | null;
  input_image_tokens: number | null;
  input_text_tokens: number | null;
  output_image_tokens: number | null;
  output_text_tokens: number | null;
}
export interface StorageSummary {
  usage_bytes: number;
  sessions_bytes: number;
  request_bytes: number;
  archive_bytes: number;
  days: {
    day: string;
    request_bytes: number;
    archive_bytes: number;
  }[];
}

export interface ImageInputCounts {
  user: number;
  tool: number;
}

export interface ImageIndicators {
  active_image_input?: boolean | null;
  image_input?: ImageInputCounts | null;
  output_image_tokens?: number | null;
}

interface TrafficSummary extends ImageIndicators {
  request_id: string;
  started_at_ms: number;
  elapsed_ms: number | null;
  failed: boolean;
  status: number | null;
  endpoint: string | null;
  provider_id: string | null;
  account_id: string | null;
  model: string | null;
  compaction?: boolean | null;
  input_image_tokens?: number | null;
  input_text_tokens?: number | null;
  output_text_tokens?: number | null;
  priority?: boolean | null;
  received_bytes: number | null;
  sent_bytes: number | null;
  input_tokens: number | null;
  output_tokens: number | null;
  cached_tokens: number | null;
  total_tokens: number | null;
}

export interface RecordedRequest extends TrafficSummary {
  day: string;
  row_id: string;
}

export interface RequestProgress extends TrafficSummary {
  active: boolean;
  elapsed_ms: number;
  sent_bytes: number;
  received_bytes: number;
}

export interface LiveSnapshot {
  in_flight: number;
  workers: number;
  reporting: number;
  oldest_pending_write_ms: number | null;
  requests: RequestProgress[];
}
export interface RoutingOverview {
  profiles: RoutingProfileSummary[];
  routes: RoutingRouteSummary[];
  model_scores: {
    pattern: string;
    section: string;
    scores: { provider: string; score: number; source: RoutingSource }[];
  }[];
}
export interface ConfigDocument {
  config_path: string;
  revision: string;
  sections: ConfigSection[];
  overview: RoutingOverview | null;
  overview_error: string | null;
}
export interface ConfigSection {
  id: string;
  area: "routing" | "configuration";
  toml: string;
  present: boolean;
  protected_paths: string[];
  fields: ConfigField[];
}
export interface ConfigField {
  path: string[];
  label: string;
  kind: "boolean" | "integer" | "text";
  value: string | null;
}
export interface ConfigEdit {
  section: string;
  toml: string;
}
export interface RoutingSource {
  path: string;
  section: string;
  generated: boolean;
}
export interface RoutingSummaryField {
  label: string;
  value: string;
}
export interface RoutingProfileSummary {
  id: string;
  route_id: string;
  route_kind: string;
  api_path: string | null;
  source: RoutingSource;
  fields: RoutingSummaryField[];
}
export interface RoutingRouteSummary {
  id: string;
  kind: string;
  target: string;
  source: RoutingSource;
  fields: RoutingSummaryField[];
  used_by: string[];
}
export interface AccountSnapshot {
  revision: string;
  accounts: AccountSummary[];
}
export interface AccountSummary {
  id: string;
  provider: string;
  label: string | null;
  enabled: boolean;
  tier: "active" | "fallback";
  username: string | null;
  credential_kind: string;
  credential_status: string;
  expires_at: number | null;
  last_refresh: number | null;
  can_refresh: boolean;
}
export interface UsageSummary {
  account: string | null;
  provider: string | null;
  model: string;
  requests: number;
  input_tokens: number;
  output_tokens: number;
  cached_tokens: number;
}
export interface RequestClassification {
  purpose: "compaction" | "image_understanding";
  source:
    | "endpoint"
    | "request_field"
    | "codex_prompt"
    | "claude_code_prompt"
    | "opencode_prompt";
}

export interface WebActions {
  queries: number;
  fetches: number;
}

export interface RequestSummary extends ImageIndicators {
  row_id: string;
  day: string;
  request_id: string;
  ts: number;
  endpoint: string | null;
  protocol?: string;
  web_actions?: WebActions;
  request_classification: RequestClassification | null;
  status: number | null;
  request_error: string | null;
  session_id: string | null;
  account_id: string | null;
  provider_id: string | null;
  model: string | null;
  inbound_req_method: string | null;
  inbound_req_url: string | null;
  outbound_resp_status: number | null;
  inbound_resp_status: number | null;
}

export interface RequestDetail {
  row_id: string;
  day: string;
  request: Record<string, unknown>;
}

export interface RequestPayload {
  field: string;
  value: unknown;
}

export interface LlmMessageSummary {
  index: number;
  image_count?: number;
  role: string;
  phase: string;
  kind: string;
  name: string | null;
  call_id: string | null;
  preview: string | null;
  truncated: boolean;
  content_bytes: number;
}

export interface ImageSettings {
  model?: string;
  size?: string;
  quality?: string;
  background?: string;
  output_format?: string;
}

export interface ImageRequestSummary extends ImageSettings {
  prompt?: string;
  prompt_truncated: boolean;
  n?: number;
  response?: ImageSettings;
  usage?: {
    input_tokens?: number;
    output_tokens?: number;
    total_tokens?: number;
    input_image_tokens?: number;
    input_text_tokens?: number;
    output_image_tokens?: number;
    output_text_tokens?: number;
  };
}

export interface LlmToolDefinitionSummary {
  index: number;
  name: string;
  kind: string;
  description: string | null;
  truncated: boolean;
  schema_bytes: number;
}

export interface ApprovalReview {
  action?: string;
  justification?: string;
  outcome?: "allow" | "deny";
  risk_level?: string;
  user_authorization?: string;
  rationale?: string;
  truncated?: boolean;
}

export interface LlmRequestContentSummary {
  messages: LlmMessageSummary[];
  image_request?: ImageRequestSummary;
  approval_review?: ApprovalReview;
  tool_definitions: LlmToolDefinitionSummary[];
  warning: string | null;
}

export interface LlmItemDetail {
  index: number;
  value: unknown;
}

export interface RequestPage {
  requests: RequestSummary[];
  next_cursor: string | null;
}

export interface LatestRequests extends RequestPage {
  day: string | null;
}

export interface SessionSummary {
  session_id: string;
  source: string | null;
  first_ts: number;
  last_ts: number;
  request_count: number;
  last_request_day: string;
  last_request_id: string;
  endpoint: string | null;
  status: number | null;
  account_id: string | null;
  provider_id: string | null;
  model: string | null;
}

export interface SessionNodeSummary {
  node_id: string;
  parent_node_id: string | null;
  request_id: string;
  ts: number;
  endpoint: string;
  status: number | null;
  account_id: string | null;
  provider_id: string | null;
  model: string | null;
  reduction_kind: string;
  parent_source: string;
  common_prefix_messages: number;
  request_message_count: number;
  response_message_count: number;
  message_id: string | null;
  input_message_count: number;
  output_message_count: number;
  is_head: boolean;
}

export type SessionPartContent =
  | { encoding: "text"; value: string; truncated: boolean }
  | { encoding: "json"; value: unknown }
  | { encoding: "encrypted"; byte_length: number }
  | { encoding: "binary"; byte_length: number }
  | {
      encoding: "omitted";
      original_encoding: "text" | "json" | "binary" | "unknown";
      reason: "part_limit" | "aggregate_limit";
    };

export interface SessionPart {
  part_type: string;
  byte_length: number;
  content: SessionPartContent;
}

export interface SessionMessage {
  role: string;
  status: number | null;
  parts: SessionPart[];
  parts_total: number;
}

export interface SessionMessageTruncation {
  messages_total: number;
  messages_returned: number;
  messages_omitted_before: number;
  messages_omitted_after: number;
}

export interface SessionNodeTruncation {
  request_messages: SessionMessageTruncation;
  response_messages: SessionMessageTruncation;
  parts_total: number;
  parts_returned: number;
  parts_omitted: number;
  content_bytes_total: number;
  content_bytes_returned: number;
  content_parts_truncated: number;
  binary_parts_elided: number;
}

export interface SessionDetail {
  session: SessionSummary;
  head_node_id: string | null;
  nodes: SessionNodeSummary[];
  nodes_truncated: boolean;
}

export interface SessionUsage {
  session_id: string;
  request_count: number;
  requests_with_usage: number;
  input_tokens: number | null;
  output_tokens: number | null;
  total_tokens: number | null;
  cache_read_tokens: number | null;
  cache_write_tokens: number | null;
  reasoning_tokens: number | null;
  requests: SessionRequestUsage[];
}

export interface SessionRequestUsage {
  request_id: string;
  context_tokens: number | null;
  input_delta_tokens: number | null;
  output_tokens: number | null;
}

export interface SessionNodeDetail {
  node: SessionNodeSummary;
  request_messages: SessionMessage[];
  response_messages: SessionMessage[];
  truncation: SessionNodeTruncation;
}

export interface ViewerInfo {
  requests_dir: string;
  sessions_db: string;
  usage_db: string;
}

export type RequestDayState = "available" | "empty" | "unavailable";

export interface RequestDay {
  day: string;
  state: RequestDayState;
}

export interface RequestUrlPath {
  url_path: string;
  request_count: number;
}

export type ViewName = "requests" | "sessions";
export type LoadState = "idle" | "loading" | "ready" | "error";
export type DetailTab = "overview" | "tools" | "payloads" | "metadata";
export type TimezoneMode = "local" | "utc";

export type RequestOperation = "text" | "approval" | "web" | "transcription";

export interface RequestFilters {
  query: string;
  provider_id: string;
  url_path: string;
  status: string;
  errors_only: boolean;
  has_image_input: boolean;
  operation?: RequestOperation | "images";
}

export interface TranscriptionResult {
  text: string | null;
}

export type TranscriptionAudio =
  | { mime_type: "audio/wav" | "audio/mpeg"; data_base64: string }
  | { mime_type: null; data_base64: null };

export interface TranscriptionActivity {
  with_text: number;
  empty: number;
  unavailable: number;
  failed: number;
  latency_ms: number[];
}

export interface RequestIdentity {
  day: string;
  request_id: string;
  row_id?: string;
}
export type InspectQuery =
  | { kind: "info" | "request_days" }
  | { kind: "request_url_paths"; day: string }
  | {
      kind: "requests";
      day?: string;
      limit?: number;
      cursor?: string;
      session_id?: string;
      provider_id?: string;
      url_path?: string;
      status?: number;
      errors_only?: boolean;
      images_only?: boolean;
      has_image_input?: boolean;
      operation?: RequestOperation;
      query?: string;
    }
  | { kind: "latest_requests"; limit?: number; cursor?: string }
  | { kind: "web_actions"; day: string; request_ids: string[] }
  | ({
      kind:
        | "request"
        | "request_llm_summary"
        | "request_transcription"
        | "request_transcription_audio";
    } & RequestIdentity)
  | ({ kind: "request_payload"; field: string } & RequestIdentity)
  | ({
      kind: "request_llm_message" | "request_llm_tool_definition";
      index: number;
    } & RequestIdentity)
  | { kind: "sessions"; limit?: number }
  | { kind: "session" | "session_usage"; session_id: string; limit?: number }
  | { kind: "session_node"; session_id: string; node_id: string };

export type AccountActivation = "active" | "fallback" | "disabled";
export interface AccountProvider {
  id: string;
  device_login: boolean;
  api_key: boolean;
  refresh_token: boolean;
  sources: string[];
  default_flavor: "api_key" | "refresh_token";
}
export interface AccountProbe {
  checked_at: number;
  authentication: string;
  quota_status: string;
  plan: string | null;
  headline: string | null;
  credits: string | null;
  reset_date: string | null;
  metered: { label: string; remaining: number; entitlement?: number } | null;
  secondary: {
    label: string;
    used?: number;
    total?: number;
    percent_used?: number;
    reset_at_ms?: number;
  }[];
  message: string | null;
}
export interface AccountImport {
  id: string;
  provider: string;
  source: string;
  value: string;
  flavor: "api_key" | "refresh_token";
}
export interface LoginTicket {
  login_id: string;
  user_code: string;
  verification_uri: string;
  expires_in: number;
}
export interface LoginProgress {
  login_id: string;
  phase: "waiting" | "saving" | "complete" | "ended";
}
export type AccountEdit =
  | {
      action: "update";
      id: string;
      label: string | null;
      activation: AccountActivation | "only";
    }
  | { action: "remove"; id: string };
