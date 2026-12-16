import { strict as assert } from "node:assert";
import { detailTabs, parseDetailTab } from "./detail-tabs";

const llm = detailTabs(true).map((item) => item.id);
assert.deepEqual(llm, ["overview", "tools", "payloads", "metadata"]);
assert.deepEqual(
  detailTabs(false).map((item) => item.id),
  ["overview", "payloads", "metadata"],
);
for (const tab of llm) assert.equal(parseDetailTab(tab), tab);
assert.equal(parseDetailTab("client"), "payloads");
assert.equal(parseDetailTab("provider"), "payloads");
assert.equal(parseDetailTab("raw"), "metadata");
assert.equal(parseDetailTab(null), "overview");
assert.equal(parseDetailTab("unknown"), "overview");
