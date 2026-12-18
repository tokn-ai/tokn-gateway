import { strict as assert } from "node:assert";
import { readToolDefinition } from "./tool-definition";

const parameters = {
  type: "object",
  properties: {
    path: { type: "string", description: "Relative path" },
    mode: { type: ["string", "null"], enum: ["fast", "slow", null] },
    tags: { type: "array", items: { type: "string" } },
    data: {},
  },
  required: ["path"],
};
const fn = { name: "lookup", description: "Find a record", strict: false };
for (const value of [
  { type: "function", ...fn, parameters },
  { type: "function", function: { ...fn, parameters } },
  { ...fn, input_schema: parameters },
]) {
  assert.deepEqual(readToolDefinition(value), {
    ...fn,
    has_schema: true,
    parameters: [
      {
        name: "path",
        type: "string",
        required: true,
        description: "Relative path",
      },
      {
        name: "mode",
        type: "string | null",
        required: false,
        choices: ["fast", "slow", "null"],
      },
      { name: "tags", type: "array<string>", required: false },
      { name: "data", type: "any", required: false },
    ],
  });
}

for (const value of [null, "invalid", { type: "web_search" }]) {
  assert.deepEqual(readToolDefinition(value), {
    has_schema: false,
    parameters: [],
  });
}
assert.deepEqual(readToolDefinition({ name: "shell", type: "custom" }), {
  name: "shell",
  has_schema: false,
  parameters: [],
});
assert.deepEqual(readToolDefinition({ strict: true, input_schema: {} }), {
  strict: true,
  has_schema: true,
  parameters: [],
});
assert.deepEqual(
  readToolDefinition({
    parameters: {
      required: "bad",
      properties: {
        count: { anyOf: [{ type: "integer" }, { type: "null" }] },
        flag: { enum: [true, 0] },
        extra: true,
        disabled: false,
      },
    },
  }).parameters,
  [
    { name: "count", type: "integer | null", required: false },
    { name: "flag", type: "enum", required: false, choices: ["true", "0"] },
    { name: "extra", type: "any", required: false },
    { name: "disabled", type: "never", required: false },
  ],
);

const members = [
  { name: "lookup", type: "function", parameters },
  { type: "function", function: { name: "lookup", parameters: {} } },
];
const group = readToolDefinition({
  type: "namespace",
  name: "files",
  tools: members,
});
assert.equal(group.members?.length, 2);
assert.equal(readToolDefinition(group.members?.[0]).parameters[0].name, "path");
assert.equal(readToolDefinition(group.members?.[1]).name, "lookup");
assert.deepEqual(
  readToolDefinition({ type: "namespace", tools: [] }).members,
  [],
);
assert.equal(
  readToolDefinition({ type: "namespace", tools: "not an array" }).members,
  undefined,
);
assert.equal(
  readToolDefinition({ type: "function", tools: members }).members,
  undefined,
);
