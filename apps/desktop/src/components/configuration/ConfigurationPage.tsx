import { CheckCircle2, RefreshCw, Save, Upload } from "lucide-react";
import { useId, useState, type ReactNode } from "react";
import { useConfigurationWorkspace } from "../../lib/configuration";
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
    apply_block_reason,
  } = workspace;
  const edited_sections = Object.keys(drafts).length;
  const status = operation
    ? progress[operation]
    : dirty
      ? `${edited_sections} unsaved ${edited_sections === 1 ? "section" : "sections"}`
      : workspace.apply_state === "restart_required"
        ? "Saved · restart required"
        : workspace.apply_state === "saved"
          ? "Saved to disk"
          : workspace.apply_state === "reloaded"
            ? "Gateway reloaded"
            : "Saved configuration";

  return (
    <div className="configuration-page">
      <PageHeading title={title}>
        <button
          type="button"
          disabled={busy || field_pending}
          onClick={() => {
            if (dirty) setConfirmDiscard(true);
            else void workspace.read();
          }}
        >
          <RefreshCw size={15} aria-hidden="true" />
          Refresh from disk
        </button>
      </PageHeading>
      <ErrorMessage error={workspace.error ?? ""} />
      {document ? (
        <>
          <div className="configuration-toolbar">
            <div className="configuration-file">
              <span className="configuration-status" role="status">
                <span className="configuration-state-dot" aria-hidden="true" />
                {status}
              </span>
              <span
                className="configuration-origin"
                title={document.config_path}
              >
                <code>{document.config_path}</code>
                <span className="configuration-schema">
                  {document.schema === "v2" ? "v2" : "Legacy"}
                </span>
              </span>
            </div>
            <div className="configuration-actions">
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
                Save changes
              </button>
              <button
                type="button"
                className={
                  can_apply && workspace.apply_state === "saved"
                    ? "primary"
                    : undefined
                }
                disabled={busy || !can_apply}
                aria-describedby={
                  !busy && apply_block_reason ? apply_help : undefined
                }
                onClick={() => void workspace.apply()}
              >
                <Upload size={15} aria-hidden="true" />
                Apply to gateway
              </button>
            </div>
          </div>
          {workspace.notice && (
            <p className="configuration-message" role="status">
              {workspace.notice}
            </p>
          )}
          {!busy && apply_block_reason && (
            <p
              id={apply_help}
              className="configuration-message configuration-message-muted"
            >
              {apply_block_reason}
            </p>
          )}
          {document.overlay_paths.length > 0 && (
            <details className="configuration-fragments">
              <summary>
                Configuration fragments ({document.overlay_paths.length})
              </summary>
              <p>
                These legacy fragments can override settings from the primary
                file.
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
