import { AlertTriangle, CheckCircle2, Info, X, XCircle } from "lucide-react";
import { cls } from "../lib/format";
import { useApp } from "../lib/store";

export function Toasts() {
  const { toasts, removeToast } = useApp();
  return (
    <div className="pointer-events-none fixed right-5 top-[82px] z-[70] flex w-[360px] max-w-[calc(100vw-40px)] flex-col gap-2">
      {toasts.map((t) => {
        const tone =
          t.level === "success"
            ? { border: "border-[#1a5b49]/70", bar: "bg-mint", icon: <CheckCircle2 size={16} className="text-mint" /> }
            : t.level === "warning"
              ? { border: "border-[#6b4b1b]/70", bar: "bg-amber", icon: <AlertTriangle size={16} className="text-amber" /> }
              : t.level === "error"
                ? { border: "border-[#74283a]/70", bar: "bg-rose", icon: <XCircle size={16} className="text-rose" /> }
                : { border: "border-[#274b85]/70", bar: "bg-azure", icon: <Info size={16} className="text-azure2" /> };
        return (
          <div
            key={t.id}
            className={cls(
              "pointer-events-auto relative flex items-start gap-2.5 overflow-hidden rounded-xl border bg-[#0c141f]/95 py-3 pl-4 pr-2.5 shadow-[0_18px_40px_-14px_rgba(0,0,0,0.9)] backdrop-blur-xl toast-in",
              tone.border,
            )}
          >
            <span className={cls("absolute inset-y-0 left-0 w-[3px]", tone.bar)} />
            <span className="mt-0.5 shrink-0">{tone.icon}</span>
            <p className="min-w-0 flex-1 text-[12.5px] leading-relaxed text-mist">{t.message}</p>
            <button
              onClick={() => removeToast(t.id)}
              className="mt-0.5 grid h-6 w-6 shrink-0 place-items-center rounded-md text-fog transition hover:bg-panel3 hover:text-snow focus-ring"
              aria-label="Dismiss notification"
            >
              <X size={13} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
