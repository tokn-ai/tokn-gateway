import type {
  RequestDetail,
  RequestSummary,
  RoutingOverview,
  RoutingProfileSummary,
  RoutingRouteSummary,
} from "./types";

export interface PolicyMatch {
  profile?: RoutingProfileSummary;
  route?: RoutingRouteSummary;
  basis: string;
}

function context(detail?: RequestDetail): Record<string, unknown> {
  const value = detail?.request.ctx_json;
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}

function identifier(value: unknown) {
  return typeof value === "string" && value.trim() ? value : undefined;
}

// The request store does not guarantee either ID. Never infer one from the
// client payload, provider, account, model, or pipeline name.
export function recordedPolicy(detail?: RequestDetail) {
  const ctx = context(detail);
  return {
    profile_id: identifier(ctx.profile_id),
    route_id: identifier(ctx.route_id) ?? identifier(ctx.route),
  };
}

// Match services/router/src/v2/mounts.rs. Absolute URLs can be proxy
// destinations. Preserve path segments, including escaped slashes.
function apiMount(url: string | null) {
  if (!url?.startsWith("/") || url.startsWith("//")) return;
  const path = url.split(/[?#]/, 1)[0];
  const operation =
    /\/(?:chat\/completions|messages|responses|models|providers)$/.exec(path);
  if (!operation) return;
  return path
    .slice(0, operation.index)
    .replace(/%[\da-f]{2}/gi, (escape) => escape.toUpperCase());
}

function unique<T>(matches: T[]): T | undefined {
  return matches.length === 1 ? matches[0] : undefined;
}

export function matchPolicy(
  request: RequestSummary,
  detail: RequestDetail | undefined,
  overview: RoutingOverview,
): PolicyMatch {
  // A previous detail can still be settling when the selection changes.
  const current =
    detail?.day === request.day && detail.row_id === request.row_id
      ? detail
      : undefined;
  const { profile_id, route_id } = recordedPolicy(current);
  const proxy = context(current).pipeline_id === "proxy";
  const url =
    request.inbound_req_url ?? identifier(current?.request.inbound_req_url);
  const mount = !proxy && url ? apiMount(url) : undefined;
  const by_path = mount
    ? overview.profiles.filter((profile) => profile.api_path === mount)
    : [];

  // An authored legacy profile named "default" can coexist with [defaults].
  // Only an exact mount can distinguish those two profiles.
  const matches = profile_id
    ? overview.profiles.filter((profile) => profile.id === profile_id)
    : by_path;
  const profile =
    unique(matches) ??
    (profile_id
      ? unique(by_path.filter((item) => item.id === profile_id))
      : undefined);

  if (profile && (profile_id || !route_id || profile.route_id === route_id)) {
    const route = unique(
      overview.routes.filter((item) => item.id === profile.route_id),
    );
    const basis =
      route_id && route_id !== profile.route_id
        ? "Saved profile now uses a different route"
        : profile_id && matches.length === 1
          ? "Matched by recorded profile ID"
          : "Matched by recorded API path";
    return { profile, route, basis };
  }
  if (route_id) {
    const route = unique(
      overview.routes.filter((item) => item.id === route_id),
    );
    if (route) return { route, basis: "Matched by recorded route ID" };
    return { basis: "Recorded route has no unique match" };
  }
  if (matches.length > 1) return { basis: "Multiple saved profiles match" };
  if (profile_id)
    return { basis: "Recorded profile is missing from the saved file" };
  if (proxy) return { basis: "Proxy destination only" };
  if (!url) return { basis: "No API path recorded" };
  return { basis: "No matching saved API path" };
}
