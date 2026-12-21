import { AlertCircle, AlertTriangle, CheckCircle2, RotateCcw, Save, Play } from "lucide-react";
import { cls } from "../lib/format";
import { hasPendingChanges, useApp } from "../lib/store";
import { Button } from "./ui";

export function DraftBar() {
  const store = useApp();
  const dirty = hasPendingChanges(store);
  if (!dirty) return null;
  const report = store.draftValidation;
  const errors = report?.issues.filter((i) => i.severity === "error") ?? [];
  const warnings = report?.issues.filter((i) => i.severity === "warning") ?? [];
  const running = store.telemetry.status === "running";
  const canApply = !report || report.valid;
  const busy = store.busy !== null;

  return (
    <div className="pointer-events-none fixed inset-x-0 bottom-5 z-40 flex justify-center px-6 lg:pl-[270px] lg:pr-8">
      <div className="pointer-events-auto flex max-w-[980px] items-center gap-4 rounded-2xl border border-[#31518a]/60 bg-[#0c1524]/95 px-4 py-3 shadow-[0_24px_60px_-12px_rgba(0,0,0,0.9),0_0_40px_-18px_rgba(79,141,255,0.7),inset_0_1px_0_rgba(255,255,255,0.06)] backdrop-blur-xl rise-in">
        <div className="flex min-w-0 items-center gap-3">
          <div
            className={cls(
              "grid h-9 w-9 shrink-0 place-items-center rounded-xl border",
              canApply ? "border-[#274b85]/60 bg-[#12264a]/80 text-azure2" : "border-[#74283a]/60 bg-[#2e1019]/80 text-rose",
            )}
          >
            {canApply ? <Save size={16} /> : <AlertCircle size={16} />}
          </div>
          <div className="min-w-0">
            <div className="text-[12.5px] font-semibold text-snow">Unsaved configuration changes</div>
            <div className="mt-0.5 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[11.5px] text-fog">
              {report === null ? (
                <span>Validating…</span>
              ) : errors.length > 0 ? (
                <span className="text-[#ff9aaf]">
                  {errors.length} blocking issue{errors.length === 1 ? "" : "s"}: {errors[0].message}
                </span>
              ) : (
                <span className="flex items-center gap-1.5 text-[#7af0c2]">
                  <CheckCircle2 size={12} /> Valid configuration
                  {warnings.length > 0 ? <span className="text-amber"> · {warnings.length} warning{warnings.length === 1 ? "" : "s"}</span> : null}
                </span>
              )}
              {running && canApply ? (
                <span className="flex items-center gap-1 text-fog">
                  <AlertTriangle size={11} className="text-amber" /> Applying restarts the running engine
                </span>
              ) : null}
            </div>
          </div>
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-2">
          <Button variant="ghost" size="sm" icon={RotateCcw} disabled={busy} onClick={() => store.discardDraft()}>
            Discard
          </Button>
          {!running && canApply ? (
            <Button variant="primary" size="sm" icon={Play} disabled={busy} onClick={() => void store.applyDraft(true)}>
              Apply &amp; Start
            </Button>
          ) : null}
          <Button
            variant={running ? "primary" : "secondary"}
            size="sm"
            icon={Save}
            loading={busy}
            disabled={!canApply || busy}
            onClick={() => void store.applyDraft(false)}
          >
            {running ? "Apply & Restart" : "Apply Changes"}
          </Button>
        </div>
      </div>
    </div>
  );
}
