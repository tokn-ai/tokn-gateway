import { useState } from "react";
import { ArrowLeft, Network, PencilLine, ArrowRight } from "lucide-react";
import type { ContextProps } from "./RequestContext";
import { useConfigurationWorkspace } from "../../lib/configuration";
import { matchPolicy } from "../../lib/investigation";
import type { RoutingProfileSummary, RoutingSource } from "../../lib/types";
import { TomlEditor } from "../configuration/TomlEditor";
import { DraftActions } from "../configuration/ConfigurationPage";
import { ErrorMessage } from "../Feedback";

function profileKey(profile: RoutingProfileSummary) {
  return JSON.stringify([
    profile.id,
    profile.source.path,
    profile.source.section,
  ]);
}

function localSource(source: RoutingSource | undefined, path: string) {
  return source?.path === path && source.section ? source.section : undefined;
}

export function SavedPolicy({
  request,
  detail,
  onPolicy,
  onEdit,
  editing,
}: ContextProps) {
  const workspace = useConfigurationWorkspace();
  const { document, loading, dirty, drafts, apply_state } = workspace;
  const [manual, setManual] = useState("");
  const [selected, setSelected] = useState("");
  const overview = document?.overview;
  if (!overview || !document) {
    return (
      <section className="saved-policy">
        <h3>Saved policy</h3>
        {loading ? (
          <p role="status">Reading configuration…</p>
        ) : (
          <>
            <p>Couldn’t read the routing policy.</p>
            <button
              className="context-link"
              type="button"
              onClick={() => onPolicy({})}
            >
              Review routing <ArrowRight size={13} />
            </button>
          </>
        )}
      </section>
    );
  }
  const match = matchPolicy(request, detail, overview);
  const choice = overview.profiles.find((p) => profileKey(p) === manual);
  const profile = choice ?? match.profile;
  const route = choice
    ? overview.routes.find((r) => r.id === choice.route_id)
    : match.route;
  const pool = profile?.fields.find(
    (field) => field.label === "Account selection",
  )?.value;
  const sources = [
    localSource(profile?.source, document.config_path),
    localSource(route?.source, document.config_path),
  ]
    .filter((s): s is string => !!s)
    .filter((source, i, list) => list.indexOf(source) === i);
  function openMap() {
    onPolicy({
      profile_id: profile?.id,
      profile_section: profile?.source.section,
      route_id: route?.id,
    });
  }
  const editable = sources.filter((source) =>
    document.sections.some(
      (section) =>
        section.area === "routing" && section.id === source.split(".")[0],
    ),
  );
  if (editing) {
    const target = selected.split(".")[0];
    const section = document.sections.find(
      (item) => item.id === target && item.area === "routing",
    );
    return (
      <section className="policy-editor">
        <button
          type="button"
          className="context-link"
          onClick={() => onEdit(false)}
        >
          <ArrowLeft size={13} /> Request path
        </button>
        {section ? (
          <>
            {editable.length > 1 && (
              <div role="group" aria-label="Edit policy source">
                {editable.map((item) => (
                  <button
                    key={item}
                    type="button"
                    aria-pressed={item === selected}
                    onClick={() => setSelected(item)}
                  >
                    {item.split(".")[0] === "profiles" ? "Profile" : "Route"}
                  </button>
                ))}
              </div>
            )}
            <p>
              Editing the full {target} section. Changes are shared with
              Routing.
              {route && target === "routes" && route.used_by.length > 1
                ? " Used by " + route.used_by.join(", ") + "."
                : ""}
            </p>
            {section.protected_paths.length > 0 && (
              <p>Stored credentials stay in the file.</p>
            )}
            <TomlEditor
              label={selected}
              value={drafts[section.id] ?? section.toml}
              focus_key={selected}
              disabled={workspace.busy}
              onChange={(value) => workspace.updateDraft(section.id, value)}
            />
            <div className="policy-actions">
              <DraftActions />
            </div>
            <div className="policy-progress" role="status">
              {dirty && (
                <p>Unsaved sections · {Object.keys(drafts).join(", ")}</p>
              )}
              {workspace.notice && <p>{workspace.notice}</p>}
              {apply_state === "saved" && <p>Saved to disk · Apply pending</p>}
              {apply_state === "restart_required" && (
                <p>Gateway restart required</p>
              )}
              {workspace.apply_block_reason && !dirty && (
                <p>{workspace.apply_block_reason}</p>
              )}
            </div>
            <ErrorMessage error={workspace.error ?? ""} />
          </>
        ) : (
          <p>The section has changed on disk. Review the saved routing map.</p>
        )}
        <button className="context-link" type="button" onClick={openMap}>
          <Network size={13} /> Open routing map
        </button>
      </section>
    );
  }

  return (
    <section className="saved-policy">
      <h3>Saved policy</h3>
      <p>{choice ? "Manual comparison" : match.basis}</p>
      {overview.profiles.length > 0 && (
        <select
          aria-label="Compare saved profile"
          value={choice ? manual : ""}
          onChange={(e) => setManual(e.currentTarget.value)}
        >
          <option value="">
            {match.profile
              ? "Profile · " + match.profile.id
              : "Compare a profile…"}
          </option>
          {overview.profiles
            .filter((p) => p !== match.profile)
            .map((item) => (
              <option key={profileKey(item)} value={profileKey(item)}>
                {item.id}
                {item.api_path ? " · " + item.api_path : ""}
              </option>
            ))}
        </select>
      )}
      {(route || profile) && (
        <dl>
          <div>
            <dt>Route</dt>
            <dd>{route?.id ?? profile?.route_id ?? profile?.route_kind}</dd>
          </div>
          {route && (
            <div>
              <dt>Target</dt>
              <dd>{route.target}</dd>
            </div>
          )}
          {pool && (
            <div>
              <dt>Pool</dt>
              <dd>{pool}</dd>
            </div>
          )}
        </dl>
      )}
      {profile && profile.source.path !== document.config_path && (
        <p>Profile defined in a read-only fragment.</p>
      )}
      {dirty && (
        <p className="policy-pending">Showing saved values · Unsaved edits</p>
      )}
      {!dirty && apply_state === "saved" && (
        <p className="policy-pending">Saved · Apply pending</p>
      )}
      {apply_state === "restart_required" && (
        <p className="policy-pending">Gateway restart required</p>
      )}
      <div className="policy-links">
        {editable.length > 0 && (
          <button
            type="button"
            className="primary"
            onClick={() => {
              setSelected(editable[0]);
              onEdit(true);
            }}
          >
            <PencilLine size={13} />
            Edit policy
          </button>
        )}
        <button className="context-link" type="button" onClick={openMap}>
          <Network size={14} /> Routing map
        </button>
      </div>
    </section>
  );
}
