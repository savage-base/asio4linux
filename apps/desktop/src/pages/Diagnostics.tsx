import {
  AlertTriangle,
  CheckCircle2,
  ClipboardCheck,
  Download,
  FileText,
  FolderOpen,
  HardDrive,
  Info,
  ListChecks,
  MonitorCog,
  RefreshCw,
  Server,
  ShieldCheck,
  Sparkles,
  Stethoscope,
  Terminal,
  XCircle,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { pickSavePath, rpc } from "../lib/bridge";
import {
  Badge,
  Button,
  CodeBlock,
  CopyButton,
  EmptyState,
  InfoBanner,
  LinearBar,
  Panel,
  PanelHeader,
  ProgressRing,
  StatusIcon,
  type Tone,
} from "../components/ui";
import { cls, errorMessage, fmtDate } from "../lib/format";
import { useApp } from "../lib/store";
import type { AuditApplyResult, AuditCheck, AuditStatus, DiagnosticReport, OptimizationAudit, SystemOverview } from "../lib/types";

const auditTone: Record<AuditStatus, Tone> = { pass: "mint", warn: "amber", fail: "rose", info: "azure" };
const auditBox: Record<AuditStatus, string> = {
  pass: "border-[#1a5b49]/45 bg-[#0a2a22]/35",
  warn: "border-[#6b4b1b]/50 bg-[#2c200d]/35",
  fail: "border-[#74283a]/50 bg-[#2e1019]/40",
  info: "border-[#274b85]/45 bg-[#0e1e38]/35",
};

function stackTone(c: { installed: boolean; running: boolean }): Tone {
  if (c.installed && c.running) return "mint";
  if (c.installed) return "amber";
  return "rose";
}

function ComponentCard({ title, c, icon: Icon }: { title: string; c: SystemOverview["pipewire"]; icon: React.ElementType }) {
  const tone = stackTone(c);
  return (
    <div className="rounded-2xl border border-line/70 bg-[#080d15]/55 p-4">
      <div className="flex items-start gap-3">
        <span className={cls("grid h-9 w-9 shrink-0 place-items-center rounded-xl border", tone === "mint" ? "border-[#1a5b49]/55 bg-[#0a2a22]/65 text-mint" : tone === "amber" ? "border-[#6b4b1b]/55 bg-[#2c200d]/65 text-amber" : "border-[#74283a]/55 bg-[#2e1019]/65 text-rose")}>
          <Icon size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-[13px] font-semibold text-snow">{title}</span>
            <Badge tone={tone}>{!c.installed ? "Not found" : c.running ? "Running" : "Installed"}</Badge>
            {c.version ? <span className="mono ml-auto text-[10.5px] text-fog">v{c.version}</span> : null}
          </div>
          <p className="mt-1.5 text-[11.5px] leading-relaxed text-fog">{c.detail}</p>
        </div>
      </div>
    </div>
  );
}

export function Diagnostics() {
  const { addToast, reloadOverview, preferences } = useApp();
  const [overview, setOverview] = useState<SystemOverview | null>(null);
  const [audit, setAudit] = useState<OptimizationAudit | null>(null);
  const [report, setReport] = useState<DiagnosticReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [auditBusy, setAuditBusy] = useState(false);
  const [reportBusy, setReportBusy] = useState(false);
  const [applying, setApplying] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);
  const [exportedPath, setExportedPath] = useState<string | null>(null);

  const loadAudit = async () => {
    setAuditBusy(true);
    try {
      const a = await rpc<OptimizationAudit>("audit.run");
      setAudit(a);
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setAuditBusy(false);
    }
  };

  const loadReport = async () => {
    setReportBusy(true);
    try {
      const r = await rpc<DiagnosticReport>("diagnostics.report");
      setReport(r);
      setOverview(r.overview);
      setAudit(r.audit);
      void reloadOverview();
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setReportBusy(false);
    }
  };

  useEffect(() => {
    let cancelled = false;
    (async () => {
      setLoading(true);
      try {
        const [r] = await Promise.all([rpc<DiagnosticReport>("diagnostics.report"), reloadOverview()]);
        if (!cancelled) {
          setReport(r);
          setOverview(r.overview);
          setAudit(r.audit);
        }
      } catch (e) {
        if (!cancelled) addToast("error", errorMessage(e));
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const applyAction = async (check: AuditCheck) => {
    if (!check.apply_action) return;
    setApplying(check.id);
    try {
      const res = await rpc<AuditApplyResult>("audit.apply", { action: check.apply_action });
      if (res.ok) {
        // The daemon also broadcasts a notice; refresh audit state silently.
        await loadAudit();
      } else {
        addToast("error", res.message);
      }
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setApplying(null);
    }
  };

  const exportReport = async (useDialog: boolean) => {
    setExporting(true);
    try {
      let path: string | null = null;
      if (useDialog) {
        const stamp = new Date().toISOString().slice(0, 19).replace(/[:T]/g, "-");
        path = await pickSavePath(`asio4linux-diagnostics-${stamp}.md`, [{ name: "Markdown report", extensions: ["md"] }]);
        if (!path) return;
      }
      const res = await rpc<{ path: string; filename: string }>("diagnostics.export", path ? { path } : {});
      setExportedPath(res.path);
      addToast("success", `Diagnostic report exported to ${res.path}`);
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setExporting(false);
    }
  };

  const counts = useMemo(() => {
    const c = { pass: 0, warn: 0, fail: 0, info: 0 };
    for (const x of audit?.checks ?? []) c[x.status]++;
    return c;
  }, [audit]);

  if (loading && !overview) {
    return (
      <div className="mx-auto max-w-[1200px]">
        <Panel className="flex items-center gap-3 p-8 text-[13px] text-fog">
          <RefreshCw size={16} className="spin-slow text-azure2" /> Collecting host information, device capabilities and optimisation checks…
        </Panel>
      </div>
    );
  }

  return (
    <div className="mx-auto max-w-[1500px] space-y-5 fade-in">
      {/* System overview */}
      <Panel className="p-5">
        <PanelHeader
          eyebrow="Host & audio stack"
          title="System Overview"
          subtitle="Information is read live from the kernel, /etc/os-release, the audio libraries and the running daemon. Nothing here is simulated."
          icon={MonitorCog}
          actions={
            <>
              <Button variant="secondary" size="sm" icon={RefreshCw} loading={loading || reportBusy} onClick={() => void loadReport()}>
                Refresh All
              </Button>
            </>
          }
        />
        {overview ? (
          <>
            <div className="mt-4 grid grid-cols-2 gap-2.5 md:grid-cols-4 xl:grid-cols-6">
              <InfoCell label="Distribution" value={overview.os_name} sub={`${overview.os_version}${overview.os_like ? ` · like ${overview.os_like}` : ""}`} />
              <InfoCell label="Kernel" value={overview.kernel_release} sub={overview.kernel_version.length > 42 ? overview.kernel_version.slice(0, 42) + "…" : overview.kernel_version} mono />
              <InfoCell label="Architecture" value={overview.architecture} sub={`Host ${overview.hostname}`} mono />
              <InfoCell label="Init system" value={overview.systemd_user ? "systemd" : overview.init_system.split(" ")[0]} sub={overview.systemd_user ? "User services supported" : overview.init_system} />
              <InfoCell label="Daemon" value={`PID ${overview.daemon_pid}`} sub={`Started ${fmtDate(overview.daemon_started_at)}`} mono />
              <InfoCell label="ASIO4LINUX" value={overview.app_version} sub={`Protocol v${overview.protocol_version}`} mono />
            </div>
            <div className="mt-4 grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-4">
              <ComponentCard title="PipeWire" c={overview.pipewire} icon={Server} />
              <ComponentCard title="ALSA · libasound" c={overview.alsa} icon={HardDrive} />
              <ComponentCard title="JACK · libjack" c={overview.jack} icon={Terminal} />
              <ComponentCard title="RTKit" c={overview.rtkit} icon={ShieldCheck} />
            </div>
            <div className="mt-3 flex flex-wrap items-center gap-x-5 gap-y-1.5 text-[11px] text-fog">
              <span>Config: <span className="mono text-mist">{overview.config_dir}</span></span>
              <span>Socket: <span className="mono text-mist">{overview.socket_path}</span></span>
              <span>Exports: <span className="mono text-mist">{overview.exports_dir}</span></span>
            </div>
          </>
        ) : (
          <div className="mt-4 text-[12px] text-fog">Overview unavailable.</div>
        )}
      </Panel>

      {/* Audit */}
      <Panel className="p-5">
        <PanelHeader
          eyebrow="Optimisation assistant"
          title="Linux Audio Optimisation Audit"
          subtitle="Read-only checks of real-time permissions, CPU frequency scaling, PipeWire clocking, kernel preemption, USB power management and live stability. The daemon never applies system-level changes on its own."
          icon={Sparkles}
          actions={
            <Button variant="secondary" size="sm" icon={RefreshCw} loading={auditBusy} onClick={() => void loadAudit()}>
              Re-run Audit
            </Button>
          }
        />
        {audit ? (
          <>
            <div className="mt-5 grid grid-cols-1 gap-5 lg:grid-cols-[290px_1fr]">
              <div className="rounded-2xl border border-line/70 bg-[#080d15]/55 p-4">
                <div className="flex items-center gap-4">
                  <ProgressRing value={audit.score} size={104} stroke={8} color={audit.score >= 90 ? "#39d69a" : audit.score >= 70 ? "#4f8dff" : audit.score >= 50 ? "#ffb454" : "#ff607d"}>
                    <div className="text-center">
                      <div className="mono text-[26px] font-semibold leading-none text-snow">{audit.score}</div>
                      <div className="eyebrow mt-1 text-[8px] text-fog/70">/ 100</div>
                    </div>
                  </ProgressRing>
                  <div className="min-w-0">
                    <div className="text-[13px] font-semibold text-snow">Optimisation score</div>
                    <p className="mt-1.5 text-[11.5px] leading-relaxed text-fog">{audit.summary}</p>
                  </div>
                </div>
                <div className="mt-4 grid grid-cols-4 gap-1.5">
                  {(["pass", "warn", "fail", "info"] as AuditStatus[]).map((s) => (
                    <div key={s} className="rounded-lg border border-line/60 bg-panel/50 px-2 py-2 text-center">
                      <div className={cls("mono text-[17px] font-semibold leading-none", s === "pass" ? "text-mint" : s === "warn" ? "text-amber" : s === "fail" ? "text-rose" : "text-azure2")}>{counts[s]}</div>
                      <div className="eyebrow mt-1 text-[8px] text-fog/65">{s}</div>
                    </div>
                  ))}
                </div>
                <div className="mt-4 flex items-start gap-2 rounded-xl border border-[#274b85]/45 bg-[#0e1e38]/45 p-3 text-[11px] leading-relaxed text-fog">
                  <Info size={13} className="mt-0.5 shrink-0 text-azure2" />
                  <span>
                    Only explicitly marked user-level actions can be applied with the buttons below (for example PipeWire's runtime graph clock). Root commands are shown for you to review and run manually in a terminal.
                  </span>
                </div>
                <div className="mt-3 text-[10.5px] text-fog/65">Generated {fmtDate(audit.generated_at)}</div>
              </div>

              <div className="space-y-2.5">
                {audit.checks.map((c) => (
                  <div key={c.id} className={cls("rounded-2xl border p-4", auditBox[c.status])}>
                    <div className="flex flex-wrap items-start gap-3">
                      <div className="mt-0.5 shrink-0"><StatusIcon status={c.status} size={17} /></div>
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-[13px] font-semibold text-snow">{c.title}</span>
                          <Badge tone={auditTone[c.status]}>{c.status === "pass" ? "Pass" : c.status === "warn" ? "Recommendation" : c.status === "fail" ? "Action required" : "Info"}</Badge>
                          <Badge tone="slate">{c.category}</Badge>
                          {c.privilege === "root" ? <Badge tone="amber">requires root</Badge> : c.privilege === "user" ? <Badge tone="azure">user-level</Badge> : null}
                          {c.weight > 0 ? <span className="mono ml-auto text-[10px] text-fog/60">weight {c.weight}</span> : null}
                        </div>
                        <p className="mt-2 text-[12px] leading-relaxed text-mist">{c.detail}</p>
                        {c.status !== "pass" && c.recommendation ? (
                          <p className="mt-1.5 text-[11.5px] leading-relaxed text-fog">
                            <span className="font-medium text-mist">Recommendation: </span>
                            {c.recommendation}
                          </p>
                        ) : null}
                        {c.command ? (
                          <div className="mt-3 flex flex-wrap items-start gap-2">
                            <CodeBlock className="min-w-0 flex-1 whitespace-pre-wrap break-all">{c.command}</CodeBlock>
                            <CopyButton text={c.command} label="Copy command" size="sm" className="shrink-0" />
                          </div>
                        ) : null}
                        {c.can_apply && c.apply_action ? (
                          <div className="mt-3 flex flex-wrap items-center gap-2">
                            <Button variant="primary" size="sm" icon={ClipboardCheck} loading={applying === c.id} disabled={applying !== null} onClick={() => void applyAction(c)}>
                              {c.apply_action === "pipewire_clock" ? "Apply to running PipeWire graph" : "Apply user-level action"}
                            </Button>
                            <span className="text-[10.5px] text-fog">Applies immediately at user privilege; no root or persistent system change.</span>
                          </div>
                        ) : null}
                      </div>
                    </div>
                  </div>
                ))}
              </div>
            </div>
          </>
        ) : (
          <div className="mt-4 text-[12px] text-fog">Audit not available yet.</div>
        )}
      </Panel>

      {/* Diagnostic report */}
      <Panel className="p-5">
        <PanelHeader
          eyebrow="Support bundle"
          title="Diagnostic Report"
          subtitle="A complete Markdown snapshot: distribution, kernel, audio stack versions, connected devices, capabilities, real-time status, engine errors, XRUN history, audit results and the current configuration. Share it when asking for help."
          icon={FileText}
          actions={
            <>
              <Button variant="ghost" size="sm" icon={RefreshCw} loading={reportBusy} onClick={() => void loadReport()}>
                Regenerate
              </Button>
              <CopyButton text={report?.markdown ?? ""} label="Copy Markdown" size="sm" className={!report ? "pointer-events-none opacity-40" : ""} />
              <Button variant="secondary" size="sm" icon={FolderOpen} loading={exporting} disabled={!report || exporting} onClick={() => void exportReport(false)}>
                Quick Export
              </Button>
              <Button variant="primary" size="sm" icon={Download} loading={exporting} disabled={!report || exporting} onClick={() => void exportReport(true)}>
                Export Markdown…
              </Button>
            </>
          }
        />
        {exportedPath ? (
          <div className="mt-4 flex items-center gap-2 rounded-xl border border-[#1a5b49]/50 bg-[#0a2a22]/45 px-3.5 py-2.5 text-[12px] text-[#9bf0d2]">
            <CheckCircle2 size={14} className="shrink-0" />
            <span className="min-w-0 truncate">Report written to <span className="mono">{exportedPath}</span></span>
          </div>
        ) : null}
        {report ? (
          <div className="mt-4 grid grid-cols-1 gap-4 xl:grid-cols-[1fr_310px]">
            <div className="min-w-0 overflow-hidden rounded-2xl border border-line/70 bg-[#060a11]">
              <div className="flex items-center justify-between border-b border-line/60 px-4 py-2.5">
                <span className="mono text-[11px] text-fog">asio4linux-diagnostics.md</span>
                <span className="mono text-[10px] text-fog/60">{(report.markdown.length / 1024).toFixed(1)} KB · Markdown</span>
              </div>
              <pre className="max-h-[460px] overflow-auto whitespace-pre-wrap break-words px-4 py-4 font-mono text-[11px] leading-relaxed text-[#b9cbe6]">{report.markdown}</pre>
            </div>
            <div className="space-y-3">
              <div className="rounded-2xl border border-line/70 bg-[#080d15]/55 p-4">
                <div className="eyebrow mb-2.5 text-[9.5px]">Report contents</div>
                <div className="space-y-2 text-[12px]">
                  <Fact label="Generated" value={fmtDate(report.generated_at)} />
                  <Fact label="Devices listed" value={`${report.devices.devices.length}`} />
                  <Fact label="XRUN events" value={`${report.xruns.length}`} />
                  <Fact label="Engine errors" value={`${report.engine_errors.length}`} />
                  <Fact label="Validation issues" value={`${report.validation.error_count} errors · ${report.validation.warning_count} warnings`} />
                  <Fact label="Audit score" value={`${report.audit.score} / 100`} />
                  <Fact label="Engine status" value={report.telemetry.status} />
                </div>
              </div>
              <div className="rounded-2xl border border-line/70 bg-[#080d15]/55 p-4">
                <div className="eyebrow mb-2.5 text-[9.5px]">Engine errors &amp; log</div>
                {report.engine_errors.length === 0 ? (
                  <div className="flex items-center gap-2 text-[12px] text-fog"><CheckCircle2 size={14} className="text-mint" /> No engine errors recorded since the daemon started.</div>
                ) : (
                  <div className="max-h-[170px] space-y-1.5 overflow-y-auto pr-1">
                    {report.engine_errors.slice(-12).reverse().map((e, i) => (
                      <div key={i} className="rounded-lg border border-line/60 bg-panel/40 px-2.5 py-2 text-[11px] leading-relaxed text-mist">{e}</div>
                    ))}
                  </div>
                )}
              </div>
              <div className="flex items-start gap-2 text-[10.5px] leading-relaxed text-fog/75">
                <AlertTriangle size={12} className="mt-0.5 shrink-0" />
                <span>Reports can contain device names, USB paths, hostname and configuration. Review the Markdown before sharing publicly. No passwords or secrets are collected.</span>
              </div>
            </div>
          </div>
        ) : (
          <div className="mt-4"><EmptyState icon={FileText} title="Report not generated yet" description="Use Regenerate to collect a fresh diagnostic snapshot." /></div>
        )}
      </Panel>
    </div>
  );
}

function InfoCell({ label, value, sub, mono }: { label: string; value: string; sub?: string; mono?: boolean }) {
  return (
    <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-3.5 py-3">
      <div className="eyebrow text-[9px] text-fog/70">{label}</div>
      <div className={cls("mt-1.5 truncate text-[13px] font-semibold text-snow", mono && "mono text-[12.5px]")} title={value}>{value}</div>
      {sub ? <div className="mt-1 truncate text-[10.5px] text-fog" title={sub}>{sub}</div> : null}
    </div>
  );
}

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-center justify-between gap-3">
      <span className="text-fog">{label}</span>
      <span className="mono truncate text-right text-mist">{value}</span>
    </div>
  );
}
