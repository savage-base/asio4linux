import {
  ArrowRight,
  BookmarkPlus,
  Cable,
  Check,
  CircleSlash,
  Eraser,
  GitBranch,
  Grid3X3,
  Link2,
  Link2Off,
  Pencil,
  Save,
  SlidersHorizontal,
  Trash2,
  Volume2,
  VolumeX,
  Waypoints,
  X,
} from "lucide-react";
import { Fragment, useEffect, useMemo, useState } from "react";
import { rpc } from "../lib/bridge";
import {
  deriveChannels,
  groupChannels,
  meterById,
  virtualNodeName,
  type ChannelInfo,
} from "../lib/channels";
import { routeKey, updateRoute } from "../lib/configOps";
import { cls, fmtDb, fmtRate } from "../lib/format";
import { hasPendingChanges, useApp } from "../lib/store";
import {
  Badge,
  Button,
  EmptyState,
  Field,
  IconButton,
  InfoBanner,
  LevelMeter,
  Modal,
  Panel,
  PanelHeader,
  Slider,
  TextInput,
  Toggle,
} from "../components/ui";
import type { EngineConfig, RouteConnection } from "../lib/types";

interface CellSel {
  source: string;
  destination: string;
}

export function RoutingMatrix() {
  const store = useApp();
  const { draft, devices, telemetry: t, setDraft, addToast, reloadProfiles } = store;
  const [stereo, setStereo] = useState(true);
  const [selected, setSelected] = useState<CellSel | null>(null);
  const [srcName, setSrcName] = useState("");
  const [dstName, setDstName] = useState("");
  const [confirmClear, setConfirmClear] = useState(false);
  const [saveOpen, setSaveOpen] = useState(false);
  const [profileName, setProfileName] = useState("");
  const [profileDesc, setProfileDesc] = useState("");
  const [saving, setSaving] = useState(false);

  const { sources, destinations } = useMemo(() => deriveChannels(draft, devices.devices), [draft, devices.devices]);
  const sourceGroups = useMemo(() => groupChannels(sources), [sources]);
  const destGroups = useMemo(() => groupChannels(destinations), [destinations]);
  const sourceMap = useMemo(() => new Map(sources.map((c) => [c.id, c])), [sources]);
  const destMap = useMemo(() => new Map(destinations.map((c) => [c.id, c])), [destinations]);
  const routeMap = useMemo(() => {
    const m = new Map<string, RouteConnection>();
    for (const c of draft.routing.connections) m.set(routeKey(c), c);
    return m;
  }, [draft.routing.connections]);
  const inMeters = useMemo(() => meterById(t.input_meters), [t.input_meters]);
  const outMeters = useMemo(() => meterById(t.output_meters), [t.output_meters]);
  const running = t.status === "running";

  // Keep the selection valid when channels change (draft or devices).
  useEffect(() => {
    if (!selected) return;
    if (!sourceMap.has(selected.source) || !destMap.has(selected.destination)) {
      setSelected(null);
    }
  }, [sourceMap, destMap, selected]);

  // Sync inline rename fields with the selected cell's channels.
  useEffect(() => {
    if (!selected) return;
    const s = sourceMap.get(selected.source);
    const d = destMap.get(selected.destination);
    setSrcName(s ? s.name : "");
    setDstName(d ? d.name : "");
  }, [selected, sourceMap, destMap]);

  const activeRoutes = draft.routing.connections.filter((c) => c.enabled).length;
  const totalRoutes = draft.routing.connections.length;
  const mono = sources.length === 1 || destinations.length === 1;

  const renameChannel = (id: string, value: string, defaultName: string | undefined) => {
    setDraft((cur) => {
      const next = JSON.parse(JSON.stringify(cur)) as EngineConfig;
      const trimmed = value.trim();
      if (!trimmed || trimmed === defaultName) delete next.channel_names[id];
      else next.channel_names[id] = trimmed;
      return next;
    });
  };

  const toggleCell = (src: ChannelInfo, dst: ChannelInfo) => {
    const existing = routeMap.get(routeKey({ source: src.id, destination: dst.id }));
    const pairs: [ChannelInfo, ChannelInfo][] = [[src, dst]];
    if (stereo && src.paired_with && dst.paired_with) {
      const ps = sourceMap.get(src.paired_with);
      const pd = destMap.get(dst.paired_with);
      if (ps && pd) pairs.push([ps, pd]);
    }
    setDraft((cur) => {
      let next = cur;
      if (existing) {
        for (const [s, d] of pairs) next = updateRoute(next, s.id, d.id, null);
      } else {
        for (const [s, d] of pairs) next = updateRoute(next, s.id, d.id, { gain_db: 0, enabled: true });
      }
      return next;
    });
    setSelected({ source: src.id, destination: dst.id });
  };

  const selectedRoute = selected ? routeMap.get(routeKey(selected)) : undefined;
  const selectedSource = selected ? sourceMap.get(selected.source) : undefined;
  const selectedDest = selected ? destMap.get(selected.destination) : undefined;

  const setGain = (value: number) => {
    if (!selected || !selectedRoute || !selectedSource || !selectedDest) return;
    setDraft((cur) => {
      let next = updateRoute(cur, selected.source, selected.destination, { gain_db: value });
      if (stereo && selectedSource.paired_with && selectedDest.paired_with) {
        const pk = routeKey({ source: selectedSource.paired_with, destination: selectedDest.paired_with });
        if (cur.routing.connections.some((c) => routeKey(c) === pk)) {
          next = updateRoute(next, selectedSource.paired_with, selectedDest.paired_with, { gain_db: value });
        }
      }
      return next;
    });
  };

  const setEnabled = (enabled: boolean) => {
    if (!selected || !selectedRoute || !selectedSource || !selectedDest) return;
    setDraft((cur) => {
      let next = updateRoute(cur, selected.source, selected.destination, { enabled });
      if (stereo && selectedSource.paired_with && selectedDest.paired_with) {
        const pk = routeKey({ source: selectedSource.paired_with, destination: selectedDest.paired_with });
        if (cur.routing.connections.some((c) => routeKey(c) === pk)) {
          next = updateRoute(next, selectedSource.paired_with, selectedDest.paired_with, { enabled });
        }
      }
      return next;
    });
  };

  const removeSelected = () => {
    if (!selected) return;
    setDraft((cur) => updateRoute(cur, selected.source, selected.destination, null));
  };

  const clearAll = () => {
    setDraft((cur) => ({ ...cur, routing: { connections: [] } }));
    setConfirmClear(false);
    addToast("info", "All routing connections removed from the draft. Channel names were kept.");
  };

  const openSave = () => {
    const d = new Date();
    setProfileName(`Routing ${d.toLocaleDateString(undefined, { month: "short", day: "numeric" })} ${d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`);
    setProfileDesc(`Routing matrix snapshot: ${activeRoutes} active route${activeRoutes === 1 ? "" : "s"} across ${sources.length} sources and ${destinations.length} destinations.`);
    setSaveOpen(true);
  };

  const saveProfile = async () => {
    if (!profileName.trim()) {
      addToast("error", "Give the profile a name first.");
      return;
    }
    setSaving(true);
    try {
      await rpc("profiles.save", { name: profileName.trim(), description: profileDesc.trim(), config: draft });
      await reloadProfiles();
      addToast("success", `Profile “${profileName.trim()}” saved with the current configuration and routing.`);
      setSaveOpen(false);
    } catch (e) {
      addToast("error", (e as { message?: string })?.message ?? String(e));
    } finally {
      setSaving(false);
    }
  };

  const dirty = hasPendingChanges(store);

  if (sources.length === 0 || destinations.length === 0) {
    return (
      <div className="mx-auto max-w-[1100px] fade-in">
        <Panel className="p-8">
          <EmptyState
            icon={Waypoints}
            title={sources.length === 0 ? "No sources to route yet" : "No destinations to route to"}
            description={
              sources.length === 0
                ? "Add an input device in Audio Devices, or create a Virtual Input in Virtual Devices. Sources appear here as rows in the matrix."
                : "Add an output device in Audio Devices, or create a Virtual Output in Virtual Devices. Destinations appear here as columns in the matrix."
            }
            action={
              <div className="flex flex-wrap justify-center gap-2">
                <Button variant="primary" icon={SlidersHorizontal} onClick={() => store.setPage("devices")}>
                  Audio Devices
                </Button>
                <Button variant="secondary" icon={Cable} onClick={() => store.setPage("virtual")}>
                  Virtual Devices
                </Button>
              </div>
            }
          />
        </Panel>
      </div>
    );
  }

  return (
    <div className="mx-auto max-w-[1600px] fade-in">
      <div className="grid grid-cols-12 gap-5">
        {/* Matrix column */}
        <div className="col-span-12 space-y-4 xl:col-span-9">
          <Panel className="overflow-hidden">
            {/* Toolbar */}
            <div className="flex flex-wrap items-center gap-3 border-b border-line/70 px-5 py-4">
              <div className="flex items-center gap-3">
                <div className="grid h-9 w-9 place-items-center rounded-xl border border-[#274b85]/60 bg-[#10203a]/70 text-azure2">
                  <Grid3X3 size={17} />
                </div>
                <div>
                  <div className="eyebrow mb-0.5 text-[9.5px]">Patch bay</div>
                  <div className="text-[14px] font-semibold tracking-[-0.01em] text-snow">
                    {activeRoutes} active <span className="font-normal text-fog">/ {totalRoutes} connection{totalRoutes === 1 ? "" : "s"}</span>
                  </div>
                </div>
              </div>
              <div className="ml-auto flex flex-wrap items-center gap-2.5">
                <div className="flex items-center gap-2 rounded-lg border border-line/70 bg-[#080d15]/55 px-2.5 py-1.5">
                  <Link2 size={13} className={stereo ? "text-azure2" : "text-fog"} />
                  <span className="text-[11.5px] text-mist">Link stereo pairs</span>
                  <Toggle checked={stereo} onChange={setStereo} label="Link stereo pairs" />
                </div>
                {dirty ? <Badge tone="amber">Draft</Badge> : null}
                <Button variant="secondary" size="sm" icon={BookmarkPlus} onClick={openSave}>
                  Save as Profile
                </Button>
                <Button variant="outline" size="sm" icon={Eraser} disabled={totalRoutes === 0} onClick={() => setConfirmClear(true)}>
                  Clear
                </Button>
              </div>
            </div>

            {/* Legend */}
            <div className="flex flex-wrap items-center gap-x-5 gap-y-2 border-b border-line/60 bg-[#080d15]/45 px-5 py-2.5 text-[10.5px] text-fog">
              <span className="inline-flex items-center gap-1.5"><span className="h-2 w-2 rounded-sm bg-mint" /> Physical input</span>
              <span className="inline-flex items-center gap-1.5"><span className="h-2 w-2 rounded-sm bg-violet" /> Virtual input</span>
              <span className="inline-flex items-center gap-1.5"><span className="h-2 w-2 rounded-sm bg-azure" /> Physical output</span>
              <span className="inline-flex items-center gap-1.5"><span className="h-2 w-2 rounded-sm bg-cyanish" /> Virtual output</span>
              <span className="ml-auto inline-flex items-center gap-1.5"><span className="h-3 w-5 rounded-[4px] border border-[#5d97ff] bg-gradient-to-br from-[#3f7bf2] to-[#1b3a7a] shadow-[0_0_10px_-1px_rgba(79,141,255,0.8)]" /> Connected</span>
              <span className="inline-flex items-center gap-4 text-fog/80">
                <span>Click a cell toggles {stereo ? "the pair" : "one route"}</span>
                <span>Muted <span className="inline-block h-3 w-5 rounded-[4px] border border-dashed border-fog/50 bg-panel3 align-middle" /></span>
              </span>
            </div>

            {/* Matrix table */}
            <div className="max-h-[calc(100vh-360px)] min-h-[300px] overflow-auto">
              <table className="w-full border-separate border-spacing-0">
                <thead>
                  <tr>
                    <th className="sticky left-0 top-0 z-30 w-[250px] min-w-[250px] border-b border-r border-line2/70 bg-[#0c1320] px-4 py-2.5 text-left">
                      <div className="eyebrow text-[9.5px]">Sources ↓ / Destinations →</div>
                    </th>
                    {destGroups.map((g) => (
                      <th
                        key={g.key}
                        colSpan={g.channels.length}
                        className={cls(
                          "sticky top-0 z-20 border-b border-l border-line2/70 bg-[#0c1320] px-2 py-2 text-left",
                          g.virtual ? "text-cyanish" : "text-azure2",
                        )}
                      >
                        <div className="flex items-center gap-1.5">
                          {g.virtual ? <Cable size={11} /> : <Volume2 size={11} />}
                          <span className="truncate text-[11px] font-semibold">{g.label}</span>
                          <span className="ml-auto mono text-[9.5px] text-fog/70">{g.channels.length}ch</span>
                        </div>
                      </th>
                    ))}
                  </tr>
                  <tr>
                    <th className="sticky left-0 top-[37px] z-30 border-b border-r border-line2/70 bg-[#0c1320] px-4 py-2 text-left">
                      <span className="text-[10.5px] text-fog">Channel</span>
                    </th>
                    {destinations.map((d) => {
                      const activeCol = selected?.destination === d.id;
                      return (
                        <th
                          key={d.id}
                          title={d.name}
                          className={cls(
                            "sticky top-[37px] z-20 min-w-[50px] border-b border-l border-line/60 px-1 py-2 text-center transition-colors",
                            activeCol ? "bg-[#16294a]" : "bg-[#0a111c]",
                          )}
                        >
                          <div className={cls("mono text-[10px] font-semibold", activeCol ? "text-azure2" : "text-mist")}>{d.channel_index + 1}</div>
                          <div className="mt-0.5 truncate text-[9px] text-fog/70">{d.channel_count === 2 ? (d.channel_index === 0 ? "L" : "R") : "ch"}</div>
                        </th>
                      );
                    })}
                  </tr>
                </thead>
                <tbody>
                  {sourceGroups.map((g) => (
                    <Fragment key={g.key}>
                      <tr>
                        <td className="sticky left-0 z-10 border-b border-r border-line2/70 bg-[#0c1320] px-4 py-2">
                          <div className={cls("flex items-center gap-1.5", g.virtual ? "text-violet" : "text-mint")}>
                            {g.virtual ? <Cable size={11} /> : <ArrowRight size={11} />}
                            <span className="truncate text-[11px] font-semibold">{g.label}</span>
                            <span className="ml-auto mono text-[9.5px] text-fog/70">{g.channels.length}ch</span>
                          </div>
                        </td>
                        <td colSpan={destinations.length} className="border-b border-line2/70 bg-[#080d15]/80 px-3 py-1.5">
                          <span className="text-[10px] text-fog/60">
                            {g.virtual ? "Virtual input — audio sent here by applications enters the matrix" : "Physical input channels"}
                          </span>
                        </td>
                      </tr>
                      {g.channels.map((s) => {
                        const meter = inMeters.get(s.id);
                        const activeRow = selected?.source === s.id;
                        return (
                          <tr key={s.id} className="group/row">
                            <th
                              className={cls(
                                "sticky left-0 z-10 border-b border-r border-line/50 px-3 py-1.5 text-left align-middle transition-colors",
                                activeRow ? "bg-[#12223d]" : "bg-[#0b121d] group-hover/row:bg-[#0e1726]",
                              )}
                            >
                              <div className="flex items-center gap-2">
                                <span className={cls("h-6 w-[3px] shrink-0 rounded-full", s.virtual ? "bg-violet" : "bg-mint")} />
                                <div className="min-w-0 flex-1">
                                  <div className="flex items-center gap-1.5">
                                    <span className="truncate text-[11.5px] font-medium text-snow" title={s.name}>{s.name}</span>
                                    {s.paired_with ? <Link2 size={9} className="shrink-0 text-fog/50" /> : null}
                                  </div>
                                  <div className="mt-1 w-[112px]">
                                    <LevelMeter peak={running ? meter?.peak ?? 0 : 0} rms={running ? meter?.rms ?? 0 : 0} hold={running ? meter?.peak_hold ?? 0 : 0} active={running} />
                                  </div>
                                </div>
                                <span className="mono w-6 shrink-0 text-right text-[9.5px] text-fog/60">{s.channel_index + 1}</span>
                              </div>
                            </th>
                            {destinations.map((d) => {
                              const route = routeMap.get(routeKey({ source: s.id, destination: d.id }));
                              const isSel = selected?.source === s.id && selected?.destination === d.id;
                              const pairedCell = stereo && s.paired_with && d.paired_with;
                              const gain = route?.gain_db ?? 0;
                              return (
                                <td key={d.id} className="border-b border-l border-line/40 p-1 text-center align-middle">
                                  <button
                                    onClick={() => toggleCell(s, d)}
                                    title={`${s.name} → ${d.name}${route ? ` · ${fmtDb(gain)}${route.enabled ? "" : " (muted)"} · click to disconnect${pairedCell ? " pair" : ""}` : ` · click to connect${pairedCell ? " stereo pair" : ""}`}`}
                                    className={cls(
                                      "relative mx-auto grid h-[34px] w-[42px] place-items-center rounded-[8px] border transition-all duration-150 focus-ring",
                                      route
                                        ? route.enabled
                                          ? "border-[#5d97ff]/70 bg-gradient-to-br from-[#3f7bf2] to-[#1b3a7a] text-white shadow-[0_0_16px_-4px_rgba(79,141,255,0.85),inset_0_1px_0_rgba(255,255,255,0.25)] hover:brightness-110"
                                          : "border-dashed border-fog/45 bg-panel3/70 text-fog hover:border-fog/70"
                                        : cls(
                                            "border-line/45 bg-[#080d15]/40 hover:border-[#3e66a5]/70 hover:bg-[#12203a]/70",
                                            isSel && "border-[#5d97ff]/70 bg-[#12203a]/80",
                                          ),
                                      isSel && "ring-2 ring-azure/45 ring-offset-1 ring-offset-[#0a111c]",
                                    )}
                                  >
                                    {route ? (
                                      route.enabled ? (
                                        <span className="mono text-[9.5px] font-semibold leading-none">{gain > 0 ? "+" : ""}{gain.toFixed(gain % 1 === 0 ? 0 : 1)}</span>
                                      ) : (
                                        <VolumeX size={12} />
                                      )
                                    ) : (
                                      <span className="h-1 w-1 rounded-full bg-fog/25 opacity-0 transition-opacity group-hover/row:opacity-100" />
                                    )}
                                    {route && pairedCell ? <span className="absolute right-[4px] top-[4px] h-1 w-1 rounded-full bg-white/75" /> : null}
                                  </button>
                                </td>
                              );
                            })}
                          </tr>
                        );
                      })}
                    </Fragment>
                  ))}
                </tbody>
              </table>
            </div>

            {/* Footer summary */}
            <div className="flex flex-wrap items-center justify-between gap-3 border-t border-line/70 bg-[#080d15]/55 px-5 py-3 text-[11px] text-fog">
              <div className="flex flex-wrap items-center gap-x-5 gap-y-1">
                <span>{sources.length} source{sources.length === 1 ? "" : "s"} · {destinations.length} destination{destinations.length === 1 ? "" : "s"}</span>
                <span>Per-route gain −60 … +12 dB</span>
                <span>{mono ? "Mono layout detected — stereo pairing adjusts automatically" : stereo ? "Stereo pairs are linked when both channels exist" : "Stereo linking is off — cells toggle individually"}</span>
              </div>
              <span className="inline-flex items-center gap-1.5">
                <span className={cls("h-1.5 w-1.5 rounded-full", activeRoutes > 0 ? "bg-mint" : "bg-amber")} />
                {activeRoutes > 0 ? "Signal can flow" : "No active routes — outputs will be silent"}
              </span>
            </div>
          </Panel>

          {activeRoutes === 0 ? (
            <InfoBanner tone="amber" icon={CircleSlash} title="Silent output">
              The routing matrix has no active connections. Click any cell to connect a source to a destination, then apply the draft. Many-to-one mixes, one-to-many sends and loopbacks (virtual input → virtual output) are all valid.
            </InfoBanner>
          ) : null}
        </div>

        {/* Inspector column */}
        <div className="col-span-12 xl:col-span-3">
          <div className="sticky top-0 space-y-4">
            <Panel className="overflow-hidden">
              <div className="border-b border-line/70 px-5 py-4">
                <div className="eyebrow mb-1 flex items-center gap-2 text-[9.5px]">
                  <SlidersHorizontal size={11} className="text-azure2" /> Route inspector
                </div>
                <div className="text-[14px] font-semibold tracking-[-0.01em] text-snow">{selected ? (selectedRoute ? "Connection" : "Empty cell") : "No cell selected"}</div>
              </div>
              {!selected || !selectedSource || !selectedDest ? (
                <div className="px-5 py-8 text-center">
                  <div className="mx-auto mb-3 grid h-11 w-11 place-items-center rounded-2xl border border-line2/70 bg-panel3/60 text-fog">
                    <Grid3X3 size={19} />
                  </div>
                  <div className="text-[12.5px] font-medium text-mist">Select a matrix cell</div>
                  <p className="mt-1.5 text-[11.5px] leading-relaxed text-fog">Inspect gain, mute a route, rename its channels or disconnect it. Clicking a cell toggles the connection.</p>
                </div>
              ) : (
                <div className="space-y-4 px-5 py-4">
                  {/* Source -> Dest */}
                  <div className="space-y-2">
                    <div className="rounded-xl border border-line/70 bg-[#080d15]/60 p-3">
                      <div className="mb-1.5 flex items-center justify-between">
                        <span className="eyebrow text-[9px] text-fog/70">Source channel</span>
                        <Badge tone={selectedSource.virtual ? "violet" : "mint"}>{selectedSource.virtual ? "Virtual in" : "Physical in"}</Badge>
                      </div>
                      <div className="flex items-center gap-2">
                        <input
                          value={srcName}
                          onChange={(e) => setSrcName(e.target.value)}
                          onBlur={() => renameChannel(selectedSource.id, srcName, selectedSource.default_name)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") (e.target as HTMLInputElement).blur();
                          }}
                          className="h-8 min-w-0 flex-1 rounded-lg border border-line2/70 bg-[#070b12] px-2.5 text-[12px] text-snow outline-none transition focus:border-azure/70"
                          title="Rename this channel (stored in channel_names)"
                        />
                        <Pencil size={12} className="shrink-0 text-fog/50" />
                      </div>
                      <div className="mt-1.5 text-[10.5px] text-fog">
                        {selectedSource.device_name} · channel {selectedSource.channel_index + 1} of {selectedSource.channel_count}
                        {selectedSource.paired_with ? " · stereo pair linked" : ""}
                      </div>
                    </div>

                    <div className="flex items-center gap-2 px-1">
                      <div className="h-px flex-1 bg-gradient-to-r from-transparent via-[#3b5f9b]/70 to-transparent" />
                      <ArrowRight size={13} className={selectedRoute?.enabled ? "text-azure2" : "text-fog/50"} />
                      <div className="h-px flex-1 bg-gradient-to-r from-transparent via-[#3b5f9b]/70 to-transparent" />
                    </div>

                    <div className="rounded-xl border border-line/70 bg-[#080d15]/60 p-3">
                      <div className="mb-1.5 flex items-center justify-between">
                        <span className="eyebrow text-[9px] text-fog/70">Destination channel</span>
                        <Badge tone={selectedDest.virtual ? "cyan" : "azure"}>{selectedDest.virtual ? "Virtual out" : "Physical out"}</Badge>
                      </div>
                      <div className="flex items-center gap-2">
                        <input
                          value={dstName}
                          onChange={(e) => setDstName(e.target.value)}
                          onBlur={() => renameChannel(selectedDest.id, dstName, selectedDest.default_name)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") (e.target as HTMLInputElement).blur();
                          }}
                          className="h-8 min-w-0 flex-1 rounded-lg border border-line2/70 bg-[#070b12] px-2.5 text-[12px] text-snow outline-none transition focus:border-azure/70"
                          title="Rename this channel (stored in channel_names)"
                        />
                        <Pencil size={12} className="shrink-0 text-fog/50" />
                      </div>
                      <div className="mt-1.5 text-[10.5px] text-fog">
                        {selectedDest.device_name} · channel {selectedDest.channel_index + 1} of {selectedDest.channel_count}
                      </div>
                    </div>
                  </div>

                  {/* Route controls */}
                  {selectedRoute ? (
                    <div className="space-y-3.5 rounded-xl border border-[#274b85]/50 bg-[#0d1a30]/55 p-3.5">
                      <div className="flex items-center justify-between">
                        <span className="text-[12px] font-semibold text-snow">Route gain</span>
                        <span className={cls("mono text-[15px] font-semibold", selectedRoute.enabled ? "text-azure2" : "text-fog")}>{fmtDb(selectedRoute.gain_db)}</span>
                      </div>
                      <Slider value={selectedRoute.gain_db} min={-60} max={12} step={0.5} onChange={setGain} />
                      <div className="flex items-center justify-between text-[10px] text-fog">
                        <span>−60 dB</span>
                        <span>0 dB</span>
                        <span>+12 dB</span>
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        {[0, -3, -6, -12].map((g) => (
                          <button
                            key={g}
                            onClick={() => setGain(g)}
                            className={cls(
                              "mono rounded-md border px-2 py-1 text-[10.5px] transition focus-ring",
                              selectedRoute.gain_db === g ? "border-[#3f66a8]/80 bg-[#14284b] text-snow" : "border-line/70 bg-panel/50 text-fog hover:text-snow",
                            )}
                          >
                            {g === 0 ? "0 dB" : `${g} dB`}
                          </button>
                        ))}
                      </div>
                      <div className="flex items-center justify-between rounded-lg border border-line/60 bg-[#080d15]/60 px-2.5 py-2">
                        <div>
                          <div className="text-[11.5px] font-medium text-mist">Mute this route</div>
                          <div className="mt-0.5 text-[10px] text-fog">Keeps the connection but sends no signal</div>
                        </div>
                        <Toggle checked={!selectedRoute.enabled} onChange={(muted) => setEnabled(!muted)} label="Mute route" />
                      </div>
                      <div className="flex items-center justify-between text-[10.5px] text-fog">
                        <span>Linear gain</span>
                        <span className="mono text-mist">× {(Math.pow(10, selectedRoute.gain_db / 20)).toFixed(3)}</span>
                      </div>
                      <Button variant="danger" size="sm" icon={Trash2} className="w-full justify-center" onClick={removeSelected}>
                        Disconnect route
                      </Button>
                    </div>
                  ) : (
                    <div className="space-y-3 rounded-xl border border-dashed border-line2/80 bg-[#080d15]/50 p-3.5 text-center">
                      <div className="text-[12px] font-medium text-mist">This pair is not connected</div>
                      <p className="text-[11.5px] leading-relaxed text-fog">Create the connection with 0 dB gain{stereo && selectedSource.paired_with && selectedDest.paired_with ? ", linking both channels of the stereo pair" : ""}.</p>
                      <Button variant="primary" size="sm" icon={Link2} className="w-full justify-center" onClick={() => toggleCell(selectedSource, selectedDest)}>
                        Create connection
                      </Button>
                    </div>
                  )}
                </div>
              )}
            </Panel>

            <Panel className="p-4">
              <div className="flex items-start gap-3">
                <div className="grid h-9 w-9 shrink-0 place-items-center rounded-xl border border-[#4c3880]/50 bg-[#1c1433]/60 text-violet">
                  <GitBranch size={16} />
                </div>
                <div className="min-w-0">
                  <div className="text-[12px] font-semibold text-snow">Routing tips</div>
                  <ul className="mt-1.5 space-y-1.5 text-[11px] leading-relaxed text-fog">
                    <li>• One source can feed many destinations (fan-out), and many sources can mix into one destination.</li>
                    <li>• For loopback, enable a Virtual Input and a Virtual Output, then connect the violet rows to the cyan columns.</li>
                    <li>• Gain sums are clamped at 0 dBFS in the engine. Leave headroom for many-to-one mixes.</li>
                  </ul>
                </div>
              </div>
            </Panel>
          </div>
        </div>
      </div>

      {/* Clear confirm */}
      <Modal
        open={confirmClear}
        onClose={() => setConfirmClear(false)}
        title="Clear all routing connections?"
        subtitle="This only edits the draft configuration; the running engine is unaffected until you apply."
        icon={Eraser}
        size="sm"
        footer={
          <>
            <Button variant="ghost" onClick={() => setConfirmClear(false)}>Cancel</Button>
            <Button variant="danger" icon={Eraser} onClick={clearAll}>Clear {totalRoutes} connection{totalRoutes === 1 ? "" : "s"}</Button>
          </>
        }
      >
        <p className="text-[12.5px] leading-relaxed text-mist">
          Every connection in the matrix will be removed. Channel names and custom renames are preserved. You can always discard the draft to restore the applied matrix.
        </p>
      </Modal>

      {/* Save profile */}
      <Modal
        open={saveOpen}
        onClose={() => setSaveOpen(false)}
        title="Save configuration & routing as profile"
        subtitle="A profile stores the complete engine configuration — devices, sample rate, buffer, virtual devices and this routing matrix."
        icon={BookmarkPlus}
        size="md"
        footer={
          <>
            <Button variant="ghost" onClick={() => setSaveOpen(false)} disabled={saving}>Cancel</Button>
            <Button variant="primary" icon={Save} loading={saving} onClick={() => void saveProfile()}>Save profile</Button>
          </>
        }
      >
        <div className="space-y-4">
          <Field label="Profile name">
            <TextInput value={profileName} onChange={(e) => setProfileName(e.target.value)} placeholder="e.g. DJ Studio — Main Rig" autoFocus />
          </Field>
          <Field label="Description" hint="Optional. Explain what this setup is for and which devices it expects.">
            <textarea
              value={profileDesc}
              onChange={(e) => setProfileDesc(e.target.value)}
              rows={3}
              className="w-full resize-none rounded-[10px] border border-line2/80 bg-[#080d15] px-3 py-2 text-[13px] text-snow outline-none transition placeholder:text-fog/50 focus:border-azure/70 focus:ring-2 focus:ring-azure/15"
            />
          </Field>
          <div className="rounded-xl border border-line/70 bg-[#080d15]/55 p-3 text-[11.5px] leading-relaxed text-fog">
            <span className="text-mist">{sources.length} sources · {destinations.length} destinations · {activeRoutes} active routes</span>
            <br />
            {fmtRate(draft.sample_rate)} · {draft.buffer_frames}-frame period · {draft.virtual_devices.length} virtual device{draft.virtual_devices.length === 1 ? "" : "s"}
          </div>
        </div>
      </Modal>
    </div>
  );
}
