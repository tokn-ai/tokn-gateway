import { strict as assert } from "node:assert";
import type { RoutingOverview, RoutingProfileSummary } from "../../lib/types";
import { routingGroups, selectedPath, selectionFor } from "./routing-paths";

function profile(id: string, account: string): RoutingProfileSummary {
  return {
    id,
    api_path: "/" + id + "/v1",
    route_id: "shared",
    route_kind: "managed",
    fields: [{ label: "Account selection", value: account }],
    source: {
      path: "config.toml",
      section: "profiles." + id,
      generated: false,
    },
  };
}

const overview: RoutingOverview = {
  profiles: [profile("coding", "Atlas"), profile("research", "Cedar")],
  routes: [
    {
      id: "shared",
      kind: "managed",
      target: "Automatic provider",
      fields: [{ label: "Retry", value: "Never" }],
      used_by: ["coding", "research"],
      source: {
        path: "config.toml",
        section: "routes.shared",
        generated: false,
      },
    },
    {
      id: "unused",
      kind: "relay",
      target: "Original request destination",
      fields: [],
      used_by: [],
      source: {
        path: "config.toml",
        section: "routes.unused",
        generated: false,
      },
    },
  ],
  model_scores: [],
};

const groups = routingGroups(overview, "");
assert.equal(groups.length, 2);
const [shared, unused] = groups;
assert.deepEqual(
  shared.paths.map((path) => path.accounts),
  ["Atlas", "Cedar"],
);
assert.deepEqual(
  shared.paths.map((path) => path.route?.id),
  ["shared", "shared"],
);
assert.equal(unused.paths.length, 1);
assert.equal(unused.paths[0].profile, undefined);
assert.equal(unused.paths[0].accounts, undefined);
const all = groups.flatMap((group) => group.paths);
assert.equal(selectedPath(all, { route_id: "unused" }), unused.paths[0]);
assert.equal(selectedPath(all, { profile_id: "research" }), shared.paths[1]);
assert.equal(
  selectedPath(all, { profile_id: "coding", route_id: "unused" }),
  undefined,
);
assert.equal(selectedPath(all, { profile_id: "removed" }), undefined);
for (const path of all) {
  const selection = selectionFor(path, "target");
  assert.equal(selectedPath(all, selection), path);
  assert.equal(selection.node, "target");
}

assert.deepEqual(routingGroups(overview, "not present"), []);
assert.deepEqual(routingGroups(overview, "  NEVER "), [shared]);
assert.deepEqual(routingGroups(overview, "Automatic"), [shared]);
assert.deepEqual(routingGroups(overview, "original"), [unused]);
assert.deepEqual(
  routingGroups(overview, "cedar").flatMap((g) => g.paths),
  [shared.paths[1]],
);
assert.deepEqual(
  routingGroups(overview, "/coding/v1").flatMap((g) => g.paths),
  [shared.paths[0]],
);

const missing = routingGroups({ ...overview, routes: [] }, "");
assert.equal(missing.length, 2);
assert.equal(missing[0].paths[0].target, "Route unavailable");
assert.equal(missing[0].paths[0].route, undefined);
console.log("Routing map tests passed");
