import { strict as assert } from "node:assert";
import { detailTabs, parseDetailTab, requestIdentity } from "./detail-tabs";

const llm = detailTabs("conversation").map((item) => item.id);
assert.deepEqual(llm, ["overview", "tools", "payloads", "metadata"]);
assert.deepEqual(detailTabs("approval"), detailTabs("conversation"));
assert.deepEqual(requestIdentity("approval"), {
  label: "Approval",
  icon: "shield",
});
assert.deepEqual(requestIdentity("web"), { label: "Web", icon: "globe" });
assert.deepEqual(
  detailTabs("web").map(({ id, label }) => [id, label]),
  [
    ["overview", "Web"],
    ["payloads", "Payloads"],
    ["metadata", "Metadata"],
  ],
);
assert.deepEqual(
  detailTabs("http").map((item) => item.id),
  ["overview", "payloads", "metadata"],
);
assert.deepEqual(
  detailTabs("images_edits").map((item) => item.label),
  ["Image edit", "Payloads", "Metadata"],
);
assert.equal(detailTabs("images_generations")[0].label, "Image generation");
assert.deepEqual(
  detailTabs("transcription").map(({ id, label }) => [id, label]),
  [
    ["overview", "Transcription"],
    ["payloads", "Payloads"],
    ["metadata", "Metadata"],
  ],
);
for (const tab of llm) assert.equal(parseDetailTab(tab), tab);
assert.equal(parseDetailTab("client"), "payloads");
assert.equal(parseDetailTab("provider"), "payloads");
assert.equal(parseDetailTab("raw"), "metadata");
assert.equal(parseDetailTab(null), "overview");
assert.equal(parseDetailTab("unknown"), "overview");
