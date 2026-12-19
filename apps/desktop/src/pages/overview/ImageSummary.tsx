import { Image as ImageIcon } from "lucide-react";
import type { DailyActivity } from "../../lib/types";
import { imageActivity, type OpenDay, type TrendRange } from "./trends";
import { InvestigateButton } from "./InvestigateButton";
import type { InvestigationPeriod } from "./investigation-calendar";

export function ImageSummary({
  rows,
  today,
  range,
  status,
  period,
  onOpenDay,
}: {
  rows: DailyActivity[];
  today: string;
  range: TrendRange;
  status: string;
  period: InvestigationPeriod;
  onOpenDay: OpenDay;
}) {
  const images = imageActivity(rows, today, range);
  const days = new Map(
    rows.flatMap((row) =>
      row.image_usage ? [[row.day, row.image_usage] as const] : [],
    ),
  );
  return (
    <section className="trend-card trend-images" aria-label="Image activity">
      <header className="trend-card-heading">
        <h2>
          <ImageIcon size={16} aria-hidden="true" />
          Image requests
        </h2>
        <span>
          {images || !status ? (
            <>
              {images?.requests.toLocaleString() ?? 0}{" "}
              {images?.requests === 1 ? "request" : "requests"}
              {status && " · Partial"}
            </>
          ) : (
            "—"
          )}
        </span>
      </header>
      {images ? (
        <>
          <ImageTokens images={images} />
          <div className="trend-media-actions">
            <span title="All reported tokens for image requests, including conversation context">
              {images.total_tokens?.toLocaleString() ?? "—"} tokens
            </span>
            <InvestigateButton
              label="Image requests"
              period={period}
              matches={days}
              describe={({
                edits,
                generations,
                variations,
                understanding,
              }) => ({
                requests: edits + generations + variations + understanding,
                detail: [
                  edits && `${edits} ${edits === 1 ? "edit" : "edits"}`,
                  generations &&
                    `${generations} ${generations === 1 ? "generation" : "generations"}`,
                  variations &&
                    `${variations} ${variations === 1 ? "variation" : "variations"}`,
                  understanding && `${understanding} understanding`,
                ]
                  .filter(Boolean)
                  .join(" · "),
              })}
              onOpen={(day) => onOpenDay(day, { images_only: true })}
            />
          </div>
        </>
      ) : (
        <p className="trend-empty">
          {status || "No image requests in this period."}
        </p>
      )}
    </section>
  );
}

function ImageTokens({
  images,
}: {
  images: NonNullable<ReturnType<typeof imageActivity>>;
}) {
  const operations = [
    ["Edit", images.edits],
    ["Generation", images.generations],
    ["Variation", images.variations],
    ["Understanding", images.understanding],
  ] as const;
  return (
    <>
      <div className="trend-image-details">
        <dl>
          {operations.map(
            ([label, count]) =>
              count > 0 && (
                <div key={label}>
                  <dt>{label}</dt>
                  <dd>{count.toLocaleString()}</dd>
                </div>
              ),
          )}
        </dl>
        <table aria-label="Reported tokens for image requests">
          <thead>
            <tr>
              <th scope="col">Tokens</th>
              <th scope="col">Input</th>
              <th scope="col">Output</th>
            </tr>
          </thead>
          <tbody>
            <tr>
              <th scope="row">Image</th>
              <td>{images.input_image?.toLocaleString() ?? "—"}</td>
              <td>{images.output_image?.toLocaleString() ?? "—"}</td>
            </tr>
            <tr>
              <th scope="row">Text</th>
              <td>{images.input_text?.toLocaleString() ?? "—"}</td>
              <td>{images.output_text?.toLocaleString() ?? "—"}</td>
            </tr>
          </tbody>
        </table>
      </div>
      <div className="trend-image-caption">
        <span>
          {images.reports
            ? `Breakdown for ${images.reports.toLocaleString()} of ${images.requests.toLocaleString()}`
            : "No token breakdown"}
          {images.recovered > 0 && (
            <span title="Recovered from saved responses">
              {" "}
              · {images.recovered.toLocaleString()} recovered
            </span>
          )}
        </span>
      </div>
    </>
  );
}
