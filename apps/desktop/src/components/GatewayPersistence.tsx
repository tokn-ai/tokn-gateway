import { formatDuration, formatMilliseconds, shortId } from "../inspect/format";
import { delayedWriteAge } from "../lib/persistence";
import type { GatewayWorker, PersistenceStatus } from "../lib/types";

function WriteMetrics({ status }: { status: PersistenceStatus | null }) {
  if (!status) return <td colSpan={5}>Unavailable</td>;
  const {
    queue_depth,
    oldest_pending_ms,
    last_write_ms,
    write_failures,
    pending_bodies,
  } = status;
  const delay = queue_depth > 0 && delayedWriteAge(oldest_pending_ms);
  return (
    <>
      <td>{queue_depth.toLocaleString()}</td>
      <td className={delay ? "gateway-write-delay" : undefined}>
        {queue_depth ? formatDuration(0, oldest_pending_ms) : "—"}
      </td>
      <td>{formatMilliseconds(last_write_ms ?? undefined)}</td>
      <td>{pending_bodies.toLocaleString()}</td>
      <td className={write_failures ? "gateway-write-failures" : undefined}>
        {write_failures.toLocaleString()}
      </td>
    </>
  );
}

export function GatewayPersistence({ workers }: { workers: GatewayWorker[] }) {
  return (
    <section className="gateway-section" aria-labelledby="persistence-heading">
      <header>
        <h2 id="persistence-heading">Persistence</h2>
        <span>Failure counts reset on worker restart</span>
      </header>
      <div className="table-wrap gateway-table gateway-persistence">
        <table>
          <caption className="sr-only">Persistence by worker</caption>
          <thead>
            <tr>
              <th scope="col">Worker</th>
              <th
                scope="col"
                title="Events pending on the slowest writer, including the active batch"
              >
                Queued events
              </th>
              <th scope="col" title="Wait time of the oldest queued event">
                Oldest event
              </th>
              <th scope="col" title="Duration of the last write">
                Last write
              </th>
              <th scope="col" title="Queued and running body compression jobs">
                Compression jobs
              </th>
              <th scope="col">Write failures</th>
            </tr>
          </thead>
          <tbody>
            {workers.map(({ worker_id, persistence }) => (
              <tr key={worker_id}>
                <th scope="row">
                  <code title={worker_id}>{shortId(worker_id, 8)}</code>
                </th>
                <WriteMetrics status={persistence} />
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}
