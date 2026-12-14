import type {
  RoutingOverview,
  RoutingProfileSummary,
  RoutingRouteSummary,
  RoutingSummaryField,
} from "../../lib/types";

export interface RoutingFocus {
  profile_id?: string;
  route_id?: string;
  // Legacy configurations can have both [defaults] and [profiles.default].
  profile_section?: string;
}

export interface RoutingSelection extends RoutingFocus {
  node?: "profile" | "route" | "target";
}

export interface RoutingPath {
  key: string;
  profile?: RoutingProfileSummary;
  route?: RoutingRouteSummary;
  accounts?: string;
  target: string;
}

export interface RouteGroup {
  key: string;
  paths: RoutingPath[];
}

function field(fields: RoutingSummaryField[], label: string) {
  return fields.find((item) => item.label === label)?.value;
}

function matches(
  item: RoutingProfileSummary | RoutingRouteSummary,
  query: string,
) {
  const fields = item.fields.flatMap(({ label, value }) => [label, value]);
  const values =
    "api_path" in item
      ? [item.api_path, item.route_id, item.route_kind]
      : [item.kind, item.target];
  return [
    item.id,
    item.source.path,
    item.source.section,
    ...values,
    ...fields,
  ].some((item) => item?.toLowerCase().includes(query));
}

function pathFor(
  profile?: RoutingProfileSummary,
  route?: RoutingRouteSummary,
): RoutingPath {
  const fields = profile?.fields ?? [];
  const accounts =
    field(fields, "Account selection") ?? field(fields, "Account");
  const provider = field(fields, "Default provider");
  const target =
    route?.target ??
    (profile?.route_id
      ? "Route unavailable"
      : provider && provider !== "Not set"
        ? provider
        : "No default provider");
  const key = JSON.stringify([profile?.source.section, profile?.id, route?.id]);
  return { key, profile, route, accounts, target };
}

// Group only on actual route references. Legacy profiles have a mode rather
// than a named route. Credentials belong to each profile, even on shared routes.
export function routingGroups(overview: RoutingOverview, search: string) {
  const query = search.trim().toLowerCase();
  const groups = new Map<string, RouteGroup>();
  const routes = new Map(overview.routes.map((route) => [route.id, route]));
  const attached = new Set<string>();
  for (const profile of overview.profiles) {
    const route = profile.route_id ? routes.get(profile.route_id) : undefined;
    if (route) attached.add(route.id);
    if (query && !matches(profile, query) && !(route && matches(route, query)))
      continue;
    const path = pathFor(profile, route);
    const key = route ? "route:" + route.id : "profile:" + path.key;
    const group = groups.get(key) ?? { key, paths: [] };
    group.paths.push(path);
    groups.set(key, group);
  }
  for (const route of overview.routes) {
    if (attached.has(route.id) || (query && !matches(route, query))) continue;
    const key = "route:" + route.id;
    groups.set(key, { key, paths: [pathFor(undefined, route)] });
  }
  return [...groups.values()];
}

export function selectedPath(paths: RoutingPath[], selection: RoutingFocus) {
  const matches = paths.filter(
    ({ profile, route }) =>
      (selection.profile_id === undefined ||
        profile?.id === selection.profile_id) &&
      (selection.profile_section === undefined ||
        profile?.source.section === selection.profile_section) &&
      (selection.route_id === undefined || route?.id === selection.route_id),
  );
  if (selection.profile_id !== undefined && matches.length !== 1) return;
  return matches[0];
}

export function selectionFor(
  path: RoutingPath,
  node: NonNullable<RoutingSelection["node"]>,
): RoutingSelection {
  return {
    profile_id: path.profile?.id,
    profile_section: path.profile?.source.section,
    route_id: path.route?.id,
    node,
  };
}
