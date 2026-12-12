import { useEffect, useRef, useState } from "react";
import { findTomlTableLine } from "./toml-table-location";

function lineColumn(input: HTMLTextAreaElement) {
  const lines = input.value.slice(0, input.selectionStart).split("\n");
  return { line: lines.length, column: (lines.at(-1)?.length ?? 0) + 1 };
}

export function TomlEditor({
  label,
  value,
  onChange,
  disabled,
  focus_key,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  disabled?: boolean;
  focus_key?: string;
}) {
  const input = useRef<HTMLTextAreaElement>(null);
  const gutter = useRef<HTMLDivElement>(null);
  const [cursor, setCursor] = useState({ line: 1, column: 1 });
  const line_count = value.split("\n").length;

  useEffect(() => {
    const element = input.current;
    if (!element) return;
    setCursor(lineColumn(element));
  }, [value]);

  useEffect(() => {
    const element = input.current;
    if (!element || !focus_key) return;
    const lines = element.value.split("\n");
    const index = findTomlTableLine(lines, focus_key);
    element.focus({ preventScroll: true });
    if (index < 0) return;
    const offset = lines.slice(0, index).join("\n").length + Number(index > 0);
    element.setSelectionRange(offset, offset);
    element.scrollTop =
      index * Number.parseFloat(getComputedStyle(element).lineHeight);
    setCursor(lineColumn(element));
  }, [focus_key]);

  return (
    <div className="configuration-editor">
      <div className="configuration-editor-bar">
        <span>{label}</span>
        <span>TOML</span>
      </div>
      <div className="configuration-editor-body">
        <div
          className="configuration-editor-gutter"
          ref={gutter}
          aria-hidden="true"
        >
          {Array.from({ length: line_count }, (_, index) => index + 1).join(
            "\n",
          )}
        </div>
        <textarea
          ref={input}
          aria-label={label}
          disabled={disabled}
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          wrap="off"
          value={value}
          onChange={(event) => {
            onChange(event.target.value);
            setCursor(lineColumn(event.currentTarget));
          }}
          onSelect={(event) => setCursor(lineColumn(event.currentTarget))}
          onScroll={(event) => {
            if (gutter.current)
              gutter.current.scrollTop = event.currentTarget.scrollTop;
          }}
        />
      </div>
      <div className="configuration-editor-footer">
        Ln {cursor.line}, Col {cursor.column}
      </div>
    </div>
  );
}
