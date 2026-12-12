const simple_escapes = new Map([
  ["b", "\b"],
  ["t", "\t"],
  ["n", "\n"],
  ["f", "\f"],
  ["r", "\r"],
  ["e", "\x1b"],
  ['"', '"'],
  ["\\", "\\"],
]);

function decodeBasicKey(value: string): string | undefined {
  let valid = true;
  const decoded = value.replace(
    /\\(?:(x[\da-fA-F]{2}|u[\da-fA-F]{4}|U[\da-fA-F]{8})|(.)?)/g,
    (_, unicode: string | undefined, escape: string | undefined) => {
      if (unicode) {
        const code = Number.parseInt(unicode.slice(1), 16);
        if (code <= 0x10ffff && (code < 0xd800 || code > 0xdfff)) {
          return String.fromCodePoint(code);
        }
      } else {
        const character = simple_escapes.get(escape ?? "");
        if (character !== undefined) return character;
      }
      valid = false;
      return "";
    },
  );
  return valid ? decoded : undefined;
}

function keySegments(path: string): string[] | undefined {
  const token =
    /[ \t]*(?:([A-Za-z0-9_-]+)|"((?:\\.|[^"\\])*)"|'([^']*)')[ \t]*(\.|$)/y;
  const segments: string[] = [];
  for (let match = token.exec(path); match; match = token.exec(path)) {
    const [, bare, basic, literal, separator] = match;
    const key = basic === undefined ? (bare ?? literal) : decodeBasicKey(basic);
    if (key === undefined) return undefined;
    segments.push(key);
    if (!separator) return segments;
  }
  return undefined;
}

type MultilineString = '"""' | "'''";

interface ScanState {
  multiline?: MultilineString;
  value_depth: number;
}

function scanLine(line: string, state: ScanState) {
  const token = /"""|'''|"(?:\\.|[^"\\])*"|'[^']*'|[#\[\]{}]/g;
  let position = 0;
  while (position < line.length) {
    if (state.multiline) {
      const closing = state.multiline === '"""' ? /\\.|"{3,5}/g : /'{3,5}/g;
      closing.lastIndex = position;
      const match = closing.exec(line);
      if (!match) return;
      position = closing.lastIndex;
      if (!match[0].startsWith("\\")) state.multiline = undefined;
    } else {
      token.lastIndex = position;
      const match = token.exec(line);
      if (!match || match[0] === "#") return;
      position = token.lastIndex;
      const value = match[0];
      if (value === '"""' || value === "'''") state.multiline = value;
      else if (value === "[" || value === "{") state.value_depth++;
      else if (value === "]" || value === "}") {
        state.value_depth = Math.max(0, state.value_depth - 1);
      }
    }
  }
}

/** Find a table by TOML key segments, ignoring header-shaped text inside strings. */
export function findTomlTableLine(lines: string[], path: string): number {
  const expected = keySegments(path);
  if (!expected) return -1;
  const header =
    /^[ \t]*(\[\[?)((?:"(?:\\.|[^"\\])*"|'[^']*'|[^"'\[\]\r\n])+)(\]\]?)[ \t]*(?:#.*)?$/;
  const state: ScanState = { value_depth: 0 };

  return lines.findIndex((source) => {
    const line = source.replace(/\r$/, "");
    if (!state.multiline && state.value_depth === 0) {
      const match = header.exec(line);
      if (match && match[1].length === match[3].length) {
        const actual = keySegments(match[2]);
        if (
          actual?.length === expected.length &&
          actual.every((key, index) => key === expected[index])
        ) {
          return true;
        }
      }
    }
    scanLine(line, state);
    return false;
  });
}
