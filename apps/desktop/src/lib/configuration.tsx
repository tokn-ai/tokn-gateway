import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { api, browser } from "./api";
import { useGateway } from "./gateway";
import type { ConfigDocument, ConfigEdit, GatewayRuntime } from "./types";

type Operation = "reading" | "editing" | "validating" | "saving" | "applying";
type ApplyState = "idle" | "saved" | "reloaded" | "restart_required";

function useWorkspace(enabled: boolean, active: boolean) {
  const gateway = useGateway();
  const [document, setDocument] = useState<ConfigDocument>();
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [operation, setOperation] = useState<Operation | null>(null);
  const [load_error, setLoadError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [apply_error, setApplyError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [apply_state, setApplyState] = useState<ApplyState>("idle");
  const [runtime, setRuntime] = useState<GatewayRuntime | null>();
  const [runtime_error, setRuntimeError] = useState(false);
  const [field_pending, setFieldPendingState] = useState(false);
  const field_pending_ref = useRef(false);
  const busy_ref = useRef(false);
  const requested = useRef(false);
  const last_frontend = useRef<number | undefined>(undefined);

  const begin = useCallback((next: Operation) => {
    if (busy_ref.current || (field_pending_ref.current && next !== "editing")) {
      return null;
    }
    busy_ref.current = true;
    setOperation(next);
    return () => {
      busy_ref.current = false;
      setOperation(null);
    };
  }, []);

  const setFieldPending = useCallback((pending: boolean) => {
    field_pending_ref.current = pending;
    setFieldPendingState(pending);
    if (pending) {
      setError(null);
      setNotice(null);
    }
  }, []);

  const read = useCallback(
    async (keep_drafts = false) => {
      const end = begin("reading");
      if (!end) return;
      setError(null);
      try {
        const loaded = await api.readConfiguration();
        if (keep_drafts && document) {
          const overlap = Object.keys(drafts).find((id) => {
            const old_section = document.sections.find(
              (section) => section.id === id,
            );
            const new_section = loaded.sections.find(
              (section) => section.id === id,
            );
            return !new_section || old_section?.toml !== new_section.toml;
          });
          if (overlap) {
            setError(
              `The saved ${overlap.replaceAll("_", " ")} section changed. Your draft is still available for comparison.`,
            );
            return;
          }
          setNotice("Refreshed the saved configuration and kept your drafts.");
        } else {
          setDrafts({});
          setNotice(null);
        }
        setDocument(loaded);
        setLoadError(null);
        setApplyError(null);
        setApplyState("idle");
      } catch (error) {
        setLoadError(String(error));
      } finally {
        end();
      }
    },
    [begin, document, drafts],
  );

  useEffect(() => {
    if (!enabled || requested.current) return;
    requested.current = true;
    void read();
  }, [enabled, read]);

  useEffect(() => {
    if (!active) return;
    let current = true;
    let pending = false;
    async function checkRuntime() {
      if (pending) return;
      pending = true;
      try {
        const status = await api.runtimeStatus();
        if (current) {
          if (status) {
            if (
              last_frontend.current !== undefined &&
              status.frontend_pid !== last_frontend.current
            ) {
              setApplyState("idle");
              setApplyError(null);
              setNotice(null);
            }
            last_frontend.current = status.frontend_pid;
          }
          setRuntime(status);
          setRuntimeError(false);
        }
      } catch {
        if (current) setRuntimeError(true);
      } finally {
        pending = false;
      }
    }
    void checkRuntime();
    const timer = window.setInterval(() => void checkRuntime(), 5000);
    return () => {
      current = false;
      window.clearInterval(timer);
    };
  }, [active]);

  function updateDraft(section: string, toml: string) {
    const saved = document?.sections.find((item) => item.id === section);
    if (!saved) return;
    setDrafts((previous) => {
      const next = { ...previous };
      if (saved.toml === toml) delete next[section];
      else next[section] = toml;
      return next;
    });
    setError(null);
    setApplyError(null);
    setNotice(null);
  }

  const edits: ConfigEdit[] = Object.entries(drafts).map(([section, toml]) => ({
    section,
    toml,
  }));
  const dirty = edits.length > 0;
  function applyBlockReason() {
    if (field_pending)
      return "Update the draft or cancel your field edit in Configuration.";
    if (load_error)
      return "Refresh the configuration from disk before applying.";
    if (dirty) return "Save your drafts before applying changes.";
    if (runtime_error || (browser && gateway.error))
      return "Gateway status is unavailable.";
    if (runtime === undefined) return "Checking gateway status…";
    if (runtime === null) {
      // In-process listeners can reload without a Unix frontend.
      if (browser && gateway.data?.state === "running") return null;
      return "The gateway is offline.";
    }
    if (runtime.workers.length !== 1)
      return "Apply requires one serving worker.";
    const [worker] = runtime.workers;
    if (worker.weight <= 0 || worker.state !== "current")
      return "The gateway does not have a serving worker.";
    return null;
  }

  const apply_block_reason = applyBlockReason();
  const can_apply = !!document && apply_block_reason === null;

  async function submit(save: boolean) {
    if (!document || !dirty) return;
    const end = begin(save ? "saving" : "validating");
    if (!end) return;
    setError(null);
    setNotice(null);
    try {
      if (save) {
        setDocument(await api.saveConfiguration(document.revision, edits));
        setDrafts({});
        setLoadError(null);
        if (browser) await gateway.refresh();
        setApplyState("saved");
        setNotice("Configuration saved to disk.");
      } else {
        await api.validateConfiguration(document.revision, edits);
        setNotice("Draft passed configuration validation.");
      }
    } catch (error) {
      setError(String(error));
    } finally {
      end();
    }
  }

  async function apply() {
    if (!document || !can_apply) return;
    const end = begin("applying");
    if (!end) return;
    setError(null);
    setApplyError(null);
    setNotice(null);
    try {
      setNotice(await api.applyConfiguration(document.revision));
      if (browser) await gateway.refresh();
      setApplyState("reloaded");
    } catch (error) {
      const message = String(error);
      setApplyError(message);
      setApplyState(/restart/i.test(message) ? "restart_required" : "saved");
    } finally {
      end();
    }
  }

  // The browser receives the listener's real watch result, including
  // automatic activation and restart-only changes made by another editor.
  const watched = gateway.error ? undefined : gateway.data?.configuration;
  const active_state: ApplyState =
    watched === "restart_required"
      ? "restart_required"
      : watched === "current" && apply_state !== "idle"
        ? "reloaded"
        : watched && watched !== "current"
          ? "saved"
          : apply_state;

  return {
    document,
    drafts,
    updateDraft,
    dirty,
    field_pending,
    setFieldPending,
    busy: operation !== null,
    operation,
    loading: operation === "reading" || (!document && !load_error),
    error: error || load_error || apply_error,
    notice,
    watched,
    apply_state: active_state,
    can_apply,
    apply_block_reason,
    read,
    validate: () => submit(false),
    save: () => submit(true),
    apply,
    beginDraftEdit: () => begin("editing"),
  };
}

const ConfigurationContext = createContext<ReturnType<
  typeof useWorkspace
> | null>(null);

export function ConfigurationWorkspaceProvider({
  enabled,
  active,
  children,
}: {
  enabled: boolean;
  active: boolean;
  children: ReactNode;
}) {
  const workspace = useWorkspace(enabled, active);
  return (
    <ConfigurationContext.Provider value={workspace}>
      {children}
    </ConfigurationContext.Provider>
  );
}

export function useConfigurationWorkspace() {
  const workspace = useContext(ConfigurationContext);
  if (!workspace) throw new Error("Configuration workspace is unavailable");
  return workspace;
}
