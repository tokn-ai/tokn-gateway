import { strict as assert } from "node:assert";
import { detailTabs, parseDetailTab } from "./detail-tabs";

const llm = detailTabs("conversation").map((item) => item.id);
assert.deepEqual(llm, ["overview", "tools", "payloads", "metadata"]);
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
