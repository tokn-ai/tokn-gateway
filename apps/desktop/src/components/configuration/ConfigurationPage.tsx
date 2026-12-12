import {
  CheckCircle2,
  FileText,
  PencilLine,
  RefreshCw,
  Save,
  Server,
  Upload,
  type LucideIcon,
} from "lucide-react";
import { useId, useState, type ReactNode } from "react";
import { useConfigurationWorkspace } from "../../lib/configuration";
import type { ConfigSection } from "../../lib/types";
import { Empty, ErrorMessage, PageHeading } from "../Feedback";
import { Modal } from "../Modal";
import "./workspace.css";

const progress = {
  reading: "Reading configuration…",
  editing: "Updating draft…",
  validating: "Validating draft…",
  saving: "Saving changes…",
  applying: "Reloading gateway…",
};

function draftSummary(
  sections: ConfigSection[],
  drafts: Record<string, string>,
) {
  const changed = sections.filter(({ id }) => drafts[id] !== undefined);
  if (!changed.length) return "No changes";
  const routing = changed.filter(({ area }) => area === "routing").length;
  const configuration = changed.length - routing;
  return [
    routing && `${routing} in Routing`,
    configuration && `${configuration} in Configuration`,
  ]
    .filter(Boolean)
    .join(" · ");
}

export function ConfigurationSections({
  title,
  sections,
  selected,
  describe,
  onSelect,
}: {
  title: string;
  sections: ConfigSection[];
  selected: string;
  describe: (id: string) => { title: string; icon?: LucideIcon };
  onSelect: (id: string) => void;
}) {
  const { drafts, busy, field_pending } = useConfigurationWorkspace();
  return (
    <nav className="configuration-sections" aria-label={`${title} sections`}>
      {sections.map(({ id, area }) => {
        const { title, icon: Icon } = describe(id);
        const dirty = drafts[id] !== undefined;
        return (
          <button
            key={id}
            type="button"
            aria-current={id === selected ? "true" : undefined}
            disabled={busy || (area === "configuration" && field_pending)}
            onClick={() => onSelect(id)}
          >
            {Icon && <Icon size={15} aria-hidden="true" />}
            {title}
            {dirty && (
              <span className="configuration-unsaved">
                <span className="sr-only">, unsaved changes</span>
              </span>
            )}
          </button>
        );
      })}
    </nav>
  );
}

export function DraftActions({ apply_help }: { apply_help?: string }) {
  const workspace = useConfigurationWorkspace();
  const {
    document,
    dirty,
    busy,
    field_pending,
    can_apply,
    apply_block_reason,
  } = workspace;
  if (!document) return null;
  return (
    <>
      <button
        type="button"
        disabled={busy || field_pending || !dirty}
        onClick={() => void workspace.validate()}
      >
        <CheckCircle2 size={15} aria-hidden="true" />
        Validate
      </button>
      <button
        type="button"
        className={dirty ? "primary" : undefined}
        disabled={busy || field_pending || !dirty}
        onClick={() => void workspace.save()}
      >
        <Save size={15} aria-hidden="true" />
        Save all changes
      </button>
      <button
        type="button"
        className={
          can_apply && workspace.apply_state === "saved" ? "primary" : undefined
        }
        disabled={busy || !can_apply}
        aria-describedby={!busy && apply_block_reason ? apply_help : undefined}
        onClick={() => void workspace.apply()}
      >
        <Upload size={15} aria-hidden="true" />
        Apply to gateway
      </button>
    </>
  );
}

export function ConfigurationPage({
  title,
  children,
}: {
  title: string;
  children: ReactNode;
}) {
  const workspace = useConfigurationWorkspace();
  const [confirm_discard, setConfirmDiscard] = useState(false);
  const apply_help = useId();
  const {
    document,
    drafts,
    dirty,
    busy,
    field_pending,
    operation,
    can_apply,
    apply_state,
    apply_block_reason,
  } = workspace;
  const gateway_label = {
    idle: can_apply ? "Ready to apply" : "Apply unavailable",
    saved: "Saved · apply pending",
    reloaded: "Last reload succeeded",
    restart_required: "Restart required",
  }[apply_state];

  return (
    <div className="configuration-page">
      <PageHeading title={title}>
        <div className="configuration-actions">
          <button
            type="button"
            disabled={busy || field_pending}
            aria-label="Refresh from disk"
            title="Refresh from disk"
            onClick={() => {
              if (dirty) setConfirmDiscard(true);
              else void workspace.read();
            }}
          >
            <RefreshCw size={15} aria-hidden="true" />
          </button>
          <DraftActions apply_help={apply_help} />
        </div>
      </PageHeading>
      <ErrorMessage error={workspace.error ?? ""} />
      {document ? (
        <>
          <div className="configuration-summary" role="status">
            <dl>
              <div>
                <dt title="Configuration file">
                  <FileText size={14} aria-hidden="true" />
                  <span className="sr-only">Configuration file</span>
                  <span className="configuration-schema">
                    {document.schema === "v2" ? "v2" : "Legacy"}
                  </span>
                </dt>
                <dd title={document.config_path}>
                  <code>{document.config_path}</code>
                </dd>
              </div>
              <div>
                <dt>
                  <PencilLine size={14} aria-hidden="true" />
                  <span className="sr-only">Unsaved sections</span>
                </dt>
                <dd className={dirty ? "has-changes" : undefined}>
                  {draftSummary(document.sections, drafts)}
                </dd>
              </div>
              <div>
                <dt>
                  <Server size={14} aria-hidden="true" />
                  <span className="sr-only">Gateway</span>
                </dt>
                <dd
                  className={
                    apply_state === "restart_required"
                      ? "has-changes"
                      : undefined
                  }
                >
                  {gateway_label}
                </dd>
              </div>
            </dl>
            {operation ? (
              <p>{progress[operation]}</p>
            ) : (
              <>
                {workspace.notice && <p>{workspace.notice}</p>}
                {apply_block_reason && (
                  <p id={apply_help} className="configuration-apply-help">
                    {apply_block_reason}
                  </p>
                )}
              </>
            )}
          </div>
          {document.overlay_paths.length > 0 && (
            <details className="configuration-fragments">
              <summary>
                Configuration fragments ({document.overlay_paths.length})
              </summary>
              <p>
                These legacy fragments can override profiles, agent bindings and
                model scores from the primary file.
              </p>
              <ul>
                {document.overlay_paths.map((path) => (
                  <li key={path}>
                    <code>{path}</code>
                  </li>
                ))}
              </ul>
            </details>
          )}
          {children}
        </>
      ) : (
        <Empty>
          {workspace.loading ? (
            <p role="status">Reading configuration…</p>
          ) : (
            <p>
              Repair or restore the configuration file, then refresh from disk.
            </p>
          )}
        </Empty>
      )}
      {confirm_discard && (
        <Modal
          title="Refresh configuration from disk?"
          onClose={() => setConfirmDiscard(false)}
        >
          <p>
            Keep your drafts if the same sections are unchanged on disk, or
            replace them with the saved configuration.
          </p>
          <div className="actions configuration-discard-actions">
            <button type="button" onClick={() => setConfirmDiscard(false)}>
              Cancel
            </button>
            <button
              type="button"
              onClick={() => {
                setConfirmDiscard(false);
                void workspace.read(true);
              }}
            >
              Refresh and keep drafts
            </button>
            <button
              type="button"
              className="danger"
              onClick={() => {
                setConfirmDiscard(false);
                void workspace.read();
              }}
            >
              Discard drafts and refresh
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}
