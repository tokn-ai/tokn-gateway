import { Image, ImagePlus, Images } from "lucide-react";
import type { DailyActivity } from "../../lib/types";
import {
  imageActivity,
  imageDays,
  imageOperationCount,
  type OpenDay,
  type TrendRange,
} from "./trends";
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
  const days = imageDays(rows);
  const count = (value: number) =>
    !images && status ? "—" : value.toLocaleString();
  return (
    <section className="trend-card trend-images" aria-label="Image activity">
      <header className="trend-card-heading">
        <h2>
          <Images size={16} aria-hidden="true" />
          Image activity
        </h2>
        <span title="A request with both an image input and an image operation counts once">
          {images || !status ? (
            <>
              {count(images?.requests ?? 0)} unique{" "}
              {images?.requests === 1 ? "request" : "requests"}
              {status && " · Partial"}
            </>
          ) : (
            "—"
          )}
        </span>
      </header>
      <div className="trend-image-actions">
        <span title="Requests with an image in the current input, including tool results">
          <Image size={15} aria-hidden="true" /> With image input
        </span>
        <strong>{count(images?.inputs ?? 0)}</strong>
        <InvestigateButton
          label="requests with image input"
          period={period}
          matches={days.inputs}
          describe={(day) => {
            const overlap =
              day.inputs + imageOperationCount(day) - day.requests;
            return {
              requests: day.inputs,
              detail: overlap
                ? `${overlap.toLocaleString()} also included an image operation`
                : "Images in the current input, including tool results",
            };
          }}
          onOpen={(day) => onOpenDay(day, { has_image_input: true })}
        />
        <span>
          <ImagePlus size={15} aria-hidden="true" /> Image operations
        </span>
        <strong>{count(images ? imageOperationCount(images) : 0)}</strong>
        <InvestigateButton
          label="image operations"
          period={period}
          matches={days.operations}
          describe={({ edits, generations, variations }) => ({
            requests: imageOperationCount({ edits, generations, variations }),
            detail: [
              edits && `${edits} ${edits === 1 ? "edit" : "edits"}`,
              generations &&
                `${generations} ${generations === 1 ? "generation" : "generations"}`,
              variations &&
                `${variations} ${variations === 1 ? "variation" : "variations"}`,
            ]
              .filter(Boolean)
              .join(" · "),
          })}
          onOpen={(day) => onOpenDay(day, { operation: "images" })}
        />
      </div>
      {images ? (
        <ImageTokens images={images} />
      ) : (
        <p className="trend-empty">
          {status || "No image activity in this period."}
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
    ["Generation", images.generations],
    ["Edit", images.edits],
    ["Variation", images.variations],
  ] as const;
  return (
    <>
      <div className="trend-image-details">
        <dl>
          {operations.map(([label, count]) => (
            <div key={label}>
              <dt>{label}</dt>
              <dd>{count.toLocaleString()}</dd>
            </div>
          ))}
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
        <span title="All reported tokens for these requests, including conversation context">
          {images.total_tokens?.toLocaleString() ?? "—"} tokens
        </span>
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
