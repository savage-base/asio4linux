import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  Info,
  Loader2,
  X,
  XCircle,
  type LucideIcon,
} from "lucide-react";
import {
  useEffect,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type InputHTMLAttributes,
  type ReactNode,
  type SelectHTMLAttributes,
} from "react";
import { cls, clamp, linearToDb } from "../lib/format";

/* ------------------------------------------------------------------ */
/* Buttons                                                             */
/* ------------------------------------------------------------------ */

type ButtonVariant = "primary" | "secondary" | "ghost" | "danger" | "outline" | "success";
type ButtonSize = "sm" | "md" | "lg" | "icon";

const buttonVariants: Record<ButtonVariant, string> = {
  primary:
    "bg-gradient-to-b from-[#6aa2ff] to-[#3d7bf2] text-white border border-[#7fb0ff]/50 shadow-[0_10px_28px_-10px_rgba(79,141,255,0.75),inset_0_1px_0_rgba(255,255,255,0.25)] hover:from-[#7cb0ff] hover:to-[#4a86f7] active:translate-y-px",
  secondary:
    "bg-panel3/80 text-snow border border-line2/80 hover:bg-[#1c2a3e] hover:border-[#385077] active:translate-y-px",
  outline:
    "bg-transparent text-mist border border-line2 hover:bg-panel3/60 hover:text-snow hover:border-[#385077]",
  ghost: "bg-transparent text-fog border border-transparent hover:bg-panel3/70 hover:text-snow",
  danger:
    "bg-[#3a1621]/80 text-[#ff9caf] border border-[#7a2b3d]/70 hover:bg-[#4a1a29] hover:text-[#ffc2ce]",
  success:
    "bg-[#0f3a2d] text-[#7af0c2] border border-[#1d6b54] hover:bg-[#144a39]",
};

const buttonSizes: Record<ButtonSize, string> = {
  sm: "h-8 px-3 text-[12px] gap-1.5 rounded-lg",
  md: "h-9 px-3.5 text-[13px] gap-2 rounded-[10px]",
  lg: "h-11 px-5 text-sm gap-2 rounded-xl",
  icon: "h-9 w-9 rounded-[10px] justify-center",
};

export function Button({
  variant = "secondary",
  size = "md",
  icon: Icon,
  iconRight: IconRight,
  loading,
  children,
  className,
  disabled,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: LucideIcon;
  iconRight?: LucideIcon;
  loading?: boolean;
}) {
  const iconSize = size === "sm" ? 14 : size === "lg" ? 17 : 15;
  return (
    <button
      {...rest}
      disabled={disabled || loading}
      className={cls(
        "inline-flex items-center font-medium whitespace-nowrap transition-all duration-150 focus-ring disabled:opacity-45 disabled:pointer-events-none select-none",
        buttonVariants[variant],
        buttonSizes[size],
        className,
      )}
    >
      {loading ? <Loader2 size={iconSize} className="spin-slow" /> : Icon ? <Icon size={iconSize} strokeWidth={2.1} /> : null}
      {children}
      {IconRight ? <IconRight size={iconSize} strokeWidth={2.1} /> : null}
    </button>
  );
}

export function IconButton({
  icon: Icon,
  label,
  variant = "ghost",
  size = "md",
  className,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  icon: LucideIcon;
  label: string;
  variant?: ButtonVariant;
  size?: "sm" | "md";
}) {
  return (
    <button
      {...rest}
      aria-label={label}
      title={label}
      className={cls(
        "inline-flex items-center justify-center transition-all duration-150 focus-ring disabled:opacity-40 disabled:pointer-events-none",
        buttonVariants[variant],
        size === "sm" ? "h-7 w-7 rounded-lg" : "h-9 w-9 rounded-[10px]",
        className,
      )}
    >
      <Icon size={size === "sm" ? 14 : 16} strokeWidth={2} />
    </button>
  );
}

/* ------------------------------------------------------------------ */
/* Panels and headers                                                  */
/* ------------------------------------------------------------------ */

export function Panel({
  children,
  className,
  as: As = "section",
}: {
  children: ReactNode;
  className?: string;
  as?: "section" | "div" | "article";
}) {
  return <As className={cls("panel", className)}>{children}</As>;
}

export function PanelHeader({
  eyebrow,
  title,
  subtitle,
  icon: Icon,
  actions,
  className,
}: {
  eyebrow?: string;
  title: ReactNode;
  subtitle?: ReactNode;
  icon?: LucideIcon;
  actions?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cls("flex items-start justify-between gap-4", className)}>
      <div className="flex items-start gap-3 min-w-0">
        {Icon ? (
          <div className="mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line2/70 bg-panel3/70 text-azure2">
            <Icon size={17} strokeWidth={2} />
          </div>
        ) : null}
        <div className="min-w-0">
          {eyebrow ? <div className="eyebrow mb-1">{eyebrow}</div> : null}
          <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-snow">{title}</h2>
          {subtitle ? <p className="mt-1 text-[12.5px] leading-relaxed text-fog">{subtitle}</p> : null}
        </div>
      </div>
      {actions ? <div className="flex shrink-0 items-center gap-2">{actions}</div> : null}
    </div>
  );
}

export function SectionTitle({
  eyebrow,
  title,
  actions,
}: {
  eyebrow?: string;
  title: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="mb-3 flex items-end justify-between gap-3">
      <div>
        {eyebrow ? <div className="eyebrow mb-1">{eyebrow}</div> : null}
        <h2 className="text-[16px] font-semibold tracking-[-0.015em] text-snow">{title}</h2>
      </div>
      {actions ? <div className="flex items-center gap-2">{actions}</div> : null}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Badges, dots, toggles                                               */
/* ------------------------------------------------------------------ */

export type Tone = "slate" | "azure" | "mint" | "amber" | "rose" | "violet" | "cyan";

const badgeTones: Record<Tone, string> = {
  slate: "bg-panel3/80 text-mist border-line2/70",
  azure: "bg-[#12264a]/80 text-[#9cc2ff] border-[#274b85]/70",
  mint: "bg-[#0c3228]/80 text-[#6ce9bd] border-[#1a5b49]/70",
  amber: "bg-[#3a2a10]/80 text-[#ffc778] border-[#6b4b1b]/70",
  rose: "bg-[#3b1521]/80 text-[#ff9aaf] border-[#74283a]/70",
  violet: "bg-[#271b46]/80 text-[#c4b0ff] border-[#4c3880]/70",
  cyan: "bg-[#0c3040]/80 text-[#7fe2ff] border-[#1a5169]/70",
};

export function Badge({
  tone = "slate",
  children,
  className,
  dot,
  mono = true,
}: {
  tone?: Tone;
  children: ReactNode;
  className?: string;
  dot?: boolean;
  mono?: boolean;
}) {
  return (
    <span
      className={cls(
        "inline-flex items-center gap-1.5 rounded-md border px-2 py-[3px] text-[10.5px] font-medium leading-none whitespace-nowrap",
        mono && "font-mono tracking-[0.02em]",
        badgeTones[tone],
        className,
      )}
    >
      {dot ? <span className="h-1.5 w-1.5 rounded-full bg-current" /> : null}
      {children}
    </span>
  );
}

export function Toggle({
  checked,
  onChange,
  disabled,
  label,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
  label?: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cls(
        "relative inline-flex h-[22px] w-[40px] shrink-0 items-center rounded-full border transition-all duration-200 focus-ring disabled:opacity-40",
        checked
          ? "border-[#5f97ff]/60 bg-gradient-to-r from-[#3c79f0] to-[#5d9aff] shadow-[0_0_18px_-4px_rgba(79,141,255,0.8)]"
          : "border-line2 bg-[#131c2a]",
      )}
    >
      <span
        className={cls(
          "absolute top-1/2 h-[16px] w-[16px] -translate-y-1/2 rounded-full bg-white shadow-[0_2px_6px_rgba(0,0,0,0.5)] transition-all duration-200",
          checked ? "left-[20px]" : "left-[3px]",
        )}
      />
    </button>
  );
}

export function Checkbox({
  checked,
  onChange,
  label,
  disabled,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <label className={cls("inline-flex items-center gap-2 text-[13px] text-mist", disabled ? "opacity-50" : "cursor-pointer")}>
      <input
        type="checkbox"
        className="a4l-check h-[15px] w-[15px] rounded"
        checked={checked}
        disabled={disabled}
        onChange={(e) => onChange(e.target.checked)}
      />
      {label}
    </label>
  );
}

export function Segmented<T extends string | number>({
  value,
  options,
  onChange,
  size = "md",
  className,
}: {
  value: T;
  options: { value: T; label: ReactNode; disabled?: boolean; title?: string }[];
  onChange: (v: T) => void;
  size?: "sm" | "md";
  className?: string;
}) {
  return (
    <div className={cls("inline-flex rounded-[11px] border border-line2/70 bg-[#0a0f17] p-1", className)}>
      {options.map((o) => {
        const active = o.value === value;
        return (
          <button
            key={String(o.value)}
            type="button"
            title={o.title}
            disabled={o.disabled}
            onClick={() => onChange(o.value)}
            className={cls(
              "rounded-lg font-medium transition-all duration-150 focus-ring disabled:opacity-35 disabled:pointer-events-none",
              size === "sm" ? "px-2.5 py-1 text-[11.5px]" : "px-3.5 py-1.5 text-[12.5px]",
              active
                ? "bg-gradient-to-b from-[#263d67] to-[#1b2c4c] text-snow shadow-[0_1px_0_rgba(255,255,255,0.08)_inset,0_6px_14px_-8px_rgba(0,0,0,0.9)] border border-[#3f66a8]/60"
                : "border border-transparent text-fog hover:text-snow",
            )}
          >
            {o.label}
          </button>
        );
      })}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Form controls                                                       */
/* ------------------------------------------------------------------ */

export const inputCls =
  "h-9 w-full rounded-[10px] border border-line2/80 bg-[#080d15] px-3 text-[13px] text-snow placeholder:text-fog/50 outline-none transition focus:border-azure/70 focus:ring-2 focus:ring-azure/15";

export function TextInput({ className, ...rest }: InputHTMLAttributes<HTMLInputElement>) {
  return <input {...rest} className={cls(inputCls, className)} />;
}

export function SelectInput({ className, children, ...rest }: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <select {...rest} className={cls(inputCls, "a4l-select cursor-pointer", className)}>
      {children}
    </select>
  );
}

export function Field({
  label,
  hint,
  children,
  className,
  right,
}: {
  label: ReactNode;
  hint?: ReactNode;
  children: ReactNode;
  className?: string;
  right?: ReactNode;
}) {
  return (
    <div className={cls("space-y-1.5", className)}>
      <div className="flex items-center justify-between gap-3">
        <label className="text-[12.5px] font-medium text-mist">{label}</label>
        {right}
      </div>
      {children}
      {hint ? <div className="text-[11.5px] leading-relaxed text-fog">{hint}</div> : null}
    </div>
  );
}

export function Slider({
  value,
  min,
  max,
  step = 1,
  onChange,
  disabled,
  className,
}: {
  value: number;
  min: number;
  max: number;
  step?: number;
  onChange: (v: number) => void;
  disabled?: boolean;
  className?: string;
}) {
  const fill = clamp(((value - min) / Math.max(1, max - min)) * 100, 0, 100);
  return (
    <input
      type="range"
      className={cls("a4l-range w-full cursor-pointer", className)}
      style={{ ["--fill" as string]: `${fill}%` }}
      min={min}
      max={max}
      step={step}
      value={value}
      disabled={disabled}
      onChange={(e) => onChange(Number(e.target.value))}
    />
  );
}

/* ------------------------------------------------------------------ */
/* Banners and states                                                  */
/* ------------------------------------------------------------------ */

const bannerTones: Record<Tone, { box: string; icon: string }> = {
  slate: { box: "border-line2/70 bg-panel3/50", icon: "text-mist" },
  azure: { box: "border-[#274b85]/60 bg-[#0e1e38]/70", icon: "text-azure2" },
  mint: { box: "border-[#1a5b49]/60 bg-[#0a2a22]/70", icon: "text-mint" },
  amber: { box: "border-[#6b4b1b]/60 bg-[#2c200d]/70", icon: "text-amber" },
  rose: { box: "border-[#74283a]/60 bg-[#2e1019]/75", icon: "text-rose" },
  violet: { box: "border-[#4c3880]/60 bg-[#1c1433]/70", icon: "text-violet" },
  cyan: { box: "border-[#1a5169]/60 bg-[#0a2230]/70", icon: "text-cyanish" },
};

export function InfoBanner({
  tone = "azure",
  icon: Icon = Info,
  title,
  children,
  action,
  className,
}: {
  tone?: Tone;
  icon?: LucideIcon;
  title?: ReactNode;
  children?: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cls("flex items-start gap-3 rounded-xl border px-3.5 py-3", bannerTones[tone].box, className)}>
      <Icon size={16} className={cls("mt-0.5 shrink-0", bannerTones[tone].icon)} strokeWidth={2.1} />
      <div className="min-w-0 flex-1 text-[12.5px] leading-relaxed text-mist">
        {title ? <div className="font-semibold text-snow">{title}</div> : null}
        {children}
      </div>
      {action ? <div className="shrink-0">{action}</div> : null}
    </div>
  );
}

export function EmptyState({
  icon: Icon,
  title,
  description,
  action,
  className,
}: {
  icon: LucideIcon;
  title: string;
  description?: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cls("flex flex-col items-center justify-center rounded-2xl border border-dashed border-line2/80 bg-panel/40 px-6 py-10 text-center", className)}>
      <div className="mb-3 flex h-12 w-12 items-center justify-center rounded-2xl border border-line2/70 bg-panel3/70 text-fog">
        <Icon size={22} strokeWidth={1.8} />
      </div>
      <div className="text-sm font-semibold text-snow">{title}</div>
      {description ? <div className="mt-1.5 max-w-md text-[12.5px] leading-relaxed text-fog">{description}</div> : null}
      {action ? <div className="mt-4">{action}</div> : null}
    </div>
  );
}

export function Spinner({ size = 16, className }: { size?: number; className?: string }) {
  return <Loader2 size={size} className={cls("spin-slow text-azure2", className)} />;
}

/* ------------------------------------------------------------------ */
/* Metering                                                            */
/* ------------------------------------------------------------------ */

function meterColor(peakDb: number): string {
  if (peakDb >= -0.5) return "#ff607d";
  if (peakDb >= -6) return "#ffb454";
  if (peakDb >= -18) return "#49d5ff";
  return "#39d69a";
}

/** Map linear amplitude to a dB-scaled 0..100 meter position (-60..0 dBFS). */
export function ampToMeter(amp: number): number {
  const db = linearToDb(Math.max(0, amp));
  return clamp(((db + 60) / 60) * 100, 0, 100);
}

export function LevelMeter({
  peak,
  rms = 0,
  hold = 0,
  vertical = false,
  className,
  height = 120,
  width = 16,
  active = true,
}: {
  peak: number;
  rms?: number;
  hold?: number;
  vertical?: boolean;
  className?: string;
  height?: number;
  width?: number;
  active?: boolean;
}) {
  const peakPct = active ? ampToMeter(peak) : 0;
  const rmsPct = active ? ampToMeter(rms) : 0;
  const holdPct = active ? ampToMeter(hold) : 0;
  const color = active ? meterColor(linearToDb(peak)) : "#334155";

  if (!vertical) {
    return (
      <div className={cls("relative h-[6px] w-full overflow-visible rounded-full bg-[#111a28]", className)}>
        <div
          className="meter-fill absolute inset-y-0 left-0 rounded-full opacity-45"
          style={{ width: `${rmsPct}%`, backgroundColor: color }}
        />
        <div
          className="meter-fill absolute inset-y-0 left-0 rounded-full"
          style={{
            width: `${peakPct}%`,
            background: `linear-gradient(90deg, rgba(57,214,154,0.25), ${color})`,
          }}
        />
        {holdPct > 0.5 ? (
          <div className="meter-peak absolute -top-[2px] h-[10px] w-[2px] rounded-full bg-white/90" style={{ left: `calc(${holdPct}% - 1px)` }} />
        ) : null}
      </div>
    );
  }
  return (
    <div
      className={cls("relative overflow-hidden rounded-[5px] border border-white/[0.06] bg-[#080d15]", className)}
      style={{ width, height }}
    >
      <div className="absolute inset-0 opacity-[0.22]" style={{ backgroundImage: "repeating-linear-gradient(to top, transparent 0 11px, rgba(255,255,255,0.14) 11px 12px)" }} />
      <div
        className="meter-fill absolute inset-x-0 bottom-0 opacity-45"
        style={{ height: `${rmsPct}%`, backgroundColor: color }}
      />
      <div
        className="meter-fill absolute inset-x-0 bottom-0"
        style={{
          height: `${peakPct}%`,
          background: `linear-gradient(to top, rgba(57,214,154,0.15), ${color})`,
        }}
      />
      {holdPct > 0.5 ? (
        <div className="meter-peak absolute left-0 right-0 h-[2px] bg-white/90" style={{ bottom: `calc(${holdPct}% - 1px)` }} />
      ) : null}
    </div>
  );
}

export function LinearBar({
  value,
  max = 100,
  tone = "azure",
  className,
  height = 6,
}: {
  value: number;
  max?: number;
  tone?: Tone;
  className?: string;
  height?: number;
}) {
  const colors: Record<Tone, string> = {
    slate: "#8695ab",
    azure: "#4f8dff",
    mint: "#39d69a",
    amber: "#ffb454",
    rose: "#ff607d",
    violet: "#a78bfa",
    cyan: "#49d5ff",
  };
  const pct = clamp((value / max) * 100, 0, 100);
  return (
    <div className={cls("w-full overflow-hidden rounded-full bg-[#101927]", className)} style={{ height }}>
      <div
        className="meter-fill h-full rounded-full"
        style={{ width: `${pct}%`, backgroundColor: colors[tone], boxShadow: `0 0 12px -2px ${colors[tone]}` }}
      />
    </div>
  );
}

export function ProgressRing({
  value,
  size = 92,
  stroke = 7,
  color = "#4f8dff",
  track = "#172233",
  children,
}: {
  value: number;
  size?: number;
  stroke?: number;
  color?: string;
  track?: string;
  children?: ReactNode;
}) {
  const radius = (size - stroke) / 2;
  const circ = 2 * Math.PI * radius;
  const pct = clamp(value, 0, 100);
  const offset = circ - (pct / 100) * circ;
  return (
    <div className="relative inline-grid place-items-center" style={{ width: size, height: size }}>
      <svg width={size} height={size} className="-rotate-90">
        <circle cx={size / 2} cy={size / 2} r={radius} fill="none" stroke={track} strokeWidth={stroke} />
        <circle
          cx={size / 2}
          cy={size / 2}
          r={radius}
          fill="none"
          stroke={color}
          strokeWidth={stroke}
          strokeLinecap="round"
          strokeDasharray={circ}
          strokeDashoffset={offset}
          style={{ transition: "stroke-dashoffset 450ms cubic-bezier(0.2,0.7,0.2,1), stroke 300ms ease", filter: `drop-shadow(0 0 6px ${color}66)` }}
        />
      </svg>
      <div className="absolute inset-0 grid place-items-center">{children}</div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Modal                                                               */
/* ------------------------------------------------------------------ */

export function Modal({
  open,
  onClose,
  title,
  subtitle,
  icon: Icon,
  children,
  footer,
  size = "md",
}: {
  open: boolean;
  onClose: () => void;
  title: ReactNode;
  subtitle?: ReactNode;
  icon?: LucideIcon;
  children: ReactNode;
  footer?: ReactNode;
  size?: "sm" | "md" | "lg" | "xl";
}) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);
  if (!open) return null;
  const widths = { sm: "max-w-md", md: "max-w-xl", lg: "max-w-3xl", xl: "max-w-5xl" };
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-6">
      <div className="absolute inset-0 bg-black/70 backdrop-blur-[3px] fade-in" onClick={onClose} />
      <div className={cls("relative z-10 flex max-h-[86vh] w-full flex-col overflow-hidden rounded-2xl border border-line2/80 bg-[#0d141f] shadow-[0_40px_90px_-20px_rgba(0,0,0,0.9),inset_0_1px_0_rgba(255,255,255,0.05)] rise-in", widths[size])}>
        <div className="flex items-start gap-3 border-b border-line/80 px-5 py-4">
          {Icon ? (
            <div className="mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-line2/70 bg-panel3/70 text-azure2">
              <Icon size={17} />
            </div>
          ) : null}
          <div className="min-w-0 flex-1">
            <div className="text-[15px] font-semibold text-snow">{title}</div>
            {subtitle ? <div className="mt-1 text-[12.5px] leading-relaxed text-fog">{subtitle}</div> : null}
          </div>
          <IconButton icon={X} label="Close" onClick={onClose} size="sm" />
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">{children}</div>
        {footer ? <div className="flex items-center justify-end gap-2 border-t border-line/80 bg-[#0a1019]/70 px-5 py-3.5">{footer}</div> : null}
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* Copy button and misc                                                */
/* ------------------------------------------------------------------ */

export function copyText(text: string): Promise<boolean> {
  if (navigator.clipboard?.writeText) {
    return navigator.clipboard
      .writeText(text)
      .then(() => true)
      .catch(() => fallbackCopy(text));
  }
  return Promise.resolve(fallbackCopy(text));
}

function fallbackCopy(text: string): boolean {
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}

export function CopyButton({ text, label = "Copy", size = "sm", className }: { text: string; label?: string; size?: "sm" | "md"; className?: string }) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return (
    <Button
      variant="outline"
      size={size}
      icon={copied ? Check : Copy}
      className={cls(copied && "text-mint border-[#1a5b49]/70", className)}
      onClick={async () => {
        const ok = await copyText(text);
        if (ok) {
          setCopied(true);
          window.clearTimeout(timer.current);
          timer.current = window.setTimeout(() => setCopied(false), 1600);
        }
      }}
    >
      {copied ? "Copied" : label}
    </Button>
  );
}

export const toneForHealth: Record<string, Tone> = {
  healthy: "mint",
  degraded: "amber",
  critical: "rose",
  idle: "slate",
};

export const toneForStatus: Record<string, Tone> = {
  running: "mint",
  stopped: "slate",
  starting: "amber",
  stopping: "amber",
  error: "rose",
};

export function StatusPill({
  tone,
  children,
  pulse,
  className,
}: {
  tone: Tone;
  children: ReactNode;
  pulse?: boolean;
  className?: string;
}) {
  return (
    <span className={cls("inline-flex items-center gap-2 rounded-full border px-2.5 py-1 text-[11px] font-medium", badgeTones[tone], className)}>
      {pulse ? <span className="live-dot" /> : null}
      {children}
    </span>
  );
}

export function StatusIcon({ status, size = 16 }: { status: "pass" | "warn" | "fail" | "info"; size?: number }) {
  if (status === "pass") return <CheckCircle2 size={size} className="text-mint" />;
  if (status === "warn") return <AlertTriangle size={size} className="text-amber" />;
  if (status === "fail") return <XCircle size={size} className="text-rose" />;
  return <Info size={size} className="text-azure2" />;
}

export function CodeBlock({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <pre className={cls("mono overflow-x-auto rounded-lg border border-line/80 bg-[#070c13] px-3 py-2 text-[11.5px] leading-relaxed text-[#b9cbe6]", className)}>
      {children}
    </pre>
  );
}
