import { Code2 } from "lucide-react";
import type { RoutingOverview } from "../../lib/types";
import "./ModelScores.css";

export function ModelScores({
  rules,
  query,
  disabled,
  onEdit,
  onClear,
}: {
  rules: RoutingOverview["model_scores"];
  query: string;
  disabled: boolean;
  onEdit: (section: string, source?: string) => void;
  onClear: () => void;
}) {
  const search = query.trim().toLowerCase();
  const matches = rules.filter(({ pattern, section, scores }) =>
    [
      pattern,
      section,
      ...scores.flatMap(({ provider, score, source }) => [
        provider,
        score,
        source.path,
      ]),
    ]
      .join(" ")
      .toLowerCase()
      .includes(search),
  );
  if (!matches.length)
    return (
      <div className="empty">
        <h3>
          {search ? "No matching model scores" : "No model scores configured"}
        </h3>
        <button
          type="button"
          disabled={disabled}
          onClick={() => (search ? onClear() : onEdit("model_scores"))}
        >
          {search ? "Clear search" : "Edit model scores"}
        </button>
      </div>
    );
  return (
    <table className="routing-score-table">
      <caption className="sr-only">Saved model scores</caption>
      <thead>
        <tr>
          <th scope="col">Model pattern</th>
          <th scope="col">Provider</th>
          <th scope="col">Score</th>
          <th scope="col">Source file</th>
          <th scope="col">
            <span className="sr-only">Edit</span>
          </th>
        </tr>
      </thead>
      {matches.map(({ pattern, section, scores }) => {
        const rows = scores.length ? scores : [undefined];
        return (
          <tbody key={pattern}>
            {rows.map((entry, i) => {
              const path = entry?.source.path;
              return (
                <tr key={entry?.provider ?? ""}>
                  {i === 0 && (
                    <th rowSpan={rows.length} scope="rowgroup">
                      {pattern}
                      <code>[{section}]</code>
                    </th>
                  )}
                  <td>{entry?.provider ?? "No scores"}</td>
                  <td>{entry?.score ?? "—"}</td>
                  <td title={path}>{path?.split(/[\\/]/).at(-1) ?? "—"}</td>
                  {i === 0 && (
                    <td rowSpan={rows.length}>
                      <button
                        type="button"
                        disabled={disabled}
                        onClick={() => onEdit("model_scores", section)}
                        aria-label={"Edit source for " + pattern}
                      >
                        <Code2 size={14} aria-hidden="true" /> Edit source
                      </button>
                    </td>
                  )}
                </tr>
              );
            })}
          </tbody>
        );
      })}
    </table>
  );
}
