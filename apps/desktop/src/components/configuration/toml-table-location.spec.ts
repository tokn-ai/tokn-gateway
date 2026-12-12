import assert from "node:assert/strict";
import { findTomlTableLine } from "./toml-table-location";

const lines = [
  "[profiles.ab]",
  '[profiles."a\'b"]',
  "[ profiles . 'team]blue' ] # keep this comment",
  "[profiles.team.work]",
  "[profiles.'team.work']",
  String.raw`[profiles."caf\u00e9\U0001F331"]`,
  "[[bindings]]",
];

assert.equal(findTomlTableLine(lines, 'profiles."a\'b"'), 1);
assert.equal(findTomlTableLine(lines, 'profiles."team]blue"'), 2);
assert.equal(findTomlTableLine(lines, 'profiles."team.work"'), 4);
assert.equal(findTomlTableLine(lines, 'profiles."café🌱"'), 5);
assert.equal(findTomlTableLine(lines, "bindings"), 6);
assert.equal(findTomlTableLine(lines, 'profiles."missing"'), -1);

const example = [
  'note = """',
  String.raw`This escaped quote does not close the string: \"""`,
  '[profiles."a\'b"]',
  '"""',
  "literal = '''",
  '[profiles."a\'b"]',
  "'''",
  '# [profiles."a\'b"]',
  '[profiles."a\'b"]',
];

assert.equal(findTomlTableLine(example, 'profiles."a\'b"'), 8);
assert.equal(
  findTomlTableLine(
    ["models = [", '["defaults"]', "]", "[defaults]"],
    "defaults",
  ),
  3,
);
