import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useState,
  type ReactNode,
} from "react";
import { listen } from "@tauri-apps/api/event";
import { api, browser } from "./api";
import { useResource } from "./useResource";
import type { ConfigurationStatus, GatewayStatus } from "./types";

const configuration_messages: Record<ConfigurationStatus, string> = {
  current: "The gateway is using the saved settings.",
  pending: "Applying saved changes automatically…",
  waiting_for_worker: "Waiting for a single serving worker to apply changes.",
  invalid:
    "The gateway rejected the saved settings. Check the configuration and credentials.",
  restart_required: "Restart the gateway to apply the saved changes.",
  unreadable: "The gateway cannot read its configuration or credentials.",
  unconfirmed: "The worker has not confirmed the latest changes.",
};

export function configurationMessage(status?: GatewayStatus) {
  if (status?.configuration)
    return configuration_messages[status.configuration];
  if (status?.state === "stopped")
    return "The change will apply when the gateway starts.";
  return "The gateway picks up saved changes automatically.";
}

interface GatewayResource {
  data: GatewayStatus | undefined;
  loading: boolean;
  error: string;
  refresh: () => Promise<void>;
}

const GatewayContext = createContext<GatewayResource | null>(null);

export function GatewayProvider({ children }: { children: ReactNode }) {
  const resource = useResource(api.status);
  const [event_error, setEventError] = useState("");
  const [listener_attempt, setListenerAttempt] = useState(0);
  const refresh = useCallback(async () => {
    if (event_error) {
      setEventError("");
      setListenerAttempt((attempt) => attempt + 1);
    }
    await resource.refresh();
  }, [event_error, resource.refresh]);

  useEffect(() => {
    if (browser) {
      // The native monitor pushes status changes. In a browser poll only
      // while visible, and avoid overlapping slow status requests.
      let pending = false;
      async function check() {
        if (document.hidden || pending) return;
        pending = true;
        try {
          await resource.refresh();
        } finally {
          pending = false;
        }
      }
      const timer = window.setInterval(check, 2000);
      document.addEventListener("visibilitychange", check);
      return () => {
        window.clearInterval(timer);
        document.removeEventListener("visibilitychange", check);
      };
    }
    let disposed = false;
    const unlisten = listen<GatewayStatus>("gateway-status", (event) => {
      if (!disposed) resource.setData(event.payload);
    });
    void unlisten.catch((error) => {
      if (!disposed) setEventError(String(error));
    });
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop()).catch(() => {});
    };
  }, [resource.setData, resource.refresh, listener_attempt]);

  return (
    <GatewayContext.Provider
      value={{
        data: resource.data,
        loading: resource.loading,
        error: resource.error || event_error,
        refresh,
      }}
    >
      {children}
    </GatewayContext.Provider>
  );
}

export function useGateway() {
  const resource = useContext(GatewayContext);
  if (!resource) throw new Error("useGateway requires GatewayProvider");
  return resource;
}
