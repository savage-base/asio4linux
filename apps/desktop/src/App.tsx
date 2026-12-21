import { AlertTriangle, Loader2, RefreshCw, Terminal } from "lucide-react";
import { useEffect } from "react";
import { DraftBar } from "./components/DraftBar";
import { Sidebar } from "./components/Sidebar";
import logoUrl from "./assets/asio4linux-logo.png";
import { Toasts } from "./components/Toasts";
import { Topbar } from "./components/Topbar";
import { Button, CodeBlock } from "./components/ui";
import { Dashboard } from "./pages/Dashboard";
import { Devices } from "./pages/Devices";
import { Diagnostics } from "./pages/Diagnostics";
import { EngineSettings } from "./pages/EngineSettings";
import { Performance } from "./pages/Performance";
import { Preferences } from "./pages/Preferences";
import { Profiles } from "./pages/Profiles";
import { RoutingMatrix } from "./pages/RoutingMatrix";
import { VirtualDevices } from "./pages/VirtualDevices";
import { useApp, type PageId } from "./lib/store";

let bootKick = false;

function BootScreen() {
  return (
    <div className="app-bg flex h-screen w-screen flex-col items-center justify-center">
      <div className="relative">
        <div className="absolute inset-0 -m-10 rounded-full bg-azure/20 blur-3xl" />
        <img src={logoUrl} alt="ASIO4LINUX — Pro Audio Engine" className="relative h-auto w-[360px] max-w-[82vw] select-none" draggable={false} />
      </div>
      <div className="mt-8 flex items-center gap-2 text-[12.5px] text-fog">
        <Loader2 size={14} className="spin-slow text-azure2" />
        Connecting to the audio engine daemon…
      </div>
      <div className="mt-8 h-1 w-52 overflow-hidden rounded-full bg-panel3">
        <div className="h-full w-1/2 animate-pulse rounded-full bg-gradient-to-r from-transparent via-azure to-transparent" />
      </div>
    </div>
  );
}

function OfflineScreen({ message, bridgeError, onRetry, booting }: { message: string | null; bridgeError: string | null; onRetry: () => void; booting: boolean }) {
  return (
    <div className="app-bg flex h-screen w-screen items-center justify-center p-8">
      <div className="w-full max-w-[620px]">
        <div className="panel relative overflow-hidden p-7">
          <div className="pointer-events-none absolute -left-16 -top-20 h-56 w-56 rounded-full bg-rose/15 blur-3xl" />
          <div className="relative">
            <img src={logoUrl} alt="ASIO4LINUX — Pro Audio Engine" className="h-auto w-[270px] max-w-full select-none" draggable={false} />
            <h1 className="mt-4 text-[22px] font-semibold tracking-[-0.02em] text-snow">Engine service offline</h1>
          </div>
          <div className="relative mt-5 flex items-start gap-3 rounded-xl border border-[#74283a]/55 bg-[#2e1019]/55 px-4 py-3.5">
            <AlertTriangle size={17} className="mt-0.5 shrink-0 text-rose" />
            <div className="min-w-0 text-[12.5px] leading-relaxed text-mist">
              {message ?? "The desktop application could not reach the ASIO4LINUX audio engine daemon."}
              {bridgeError && bridgeError !== message ? <div className="mt-1.5 text-[11.5px] text-fog">{bridgeError}</div> : null}
            </div>
          </div>
          <div className="relative mt-5 space-y-2.5 text-[12.5px] leading-relaxed text-fog">
            <p>The audio engine is an independent user-level daemon. The desktop app normally starts it automatically; if that is not possible, start it manually in a terminal:</p>
            <CodeBlock>{`a4l-engine daemon
# or, if installed as a systemd user service:
systemctl --user start asio4linux-engine`}</CodeBlock>
            <p className="flex items-start gap-2 text-[11.5px]">
              <Terminal size={13} className="mt-0.5 shrink-0" />
              The engine binary must be installed or sitting next to the desktop binary. Set <span className="mono text-mist">A4L_ENGINE_BIN</span> to point at it explicitly. Logs are written to <span className="mono text-mist">~/.local/share/asio4linux/logs/engine.log</span> when the app launches the daemon.
            </p>
          </div>
          <div className="relative mt-6 flex items-center justify-end gap-2">
            <Button variant="primary" icon={RefreshCw} loading={booting} onClick={onRetry}>
              Retry Connection
            </Button>
          </div>
        </div>
        <div className="mt-4 text-center text-[11px] text-fog/60">No audio hardware is opened until you start the engine.</div>
      </div>
    </div>
  );
}

function PageView({ page }: { page: PageId }) {
  switch (page) {
    case "dashboard":
      return <Dashboard />;
    case "devices":
      return <Devices />;
    case "engine":
      return <EngineSettings />;
    case "routing":
      return <RoutingMatrix />;
    case "virtual":
      return <VirtualDevices />;
    case "profiles":
      return <Profiles />;
    case "performance":
      return <Performance />;
    case "diagnostics":
      return <Diagnostics />;
    case "preferences":
      return <Preferences />;
    default:
      return <Dashboard />;
  }
}

export default function App() {
  const { booting, connected, bootError, bridgeError, page, boot } = useApp();

  useEffect(() => {
    if (bootKick) return;
    bootKick = true;
    void boot();
  }, [boot]);

  if (bootError && !connected) {
    return (
      <OfflineScreen
        message={bootError}
        bridgeError={bridgeError}
        booting={booting}
        onRetry={() => {
          void useApp.getState().boot();
        }}
      />
    );
  }
  if (!connected) {
    if (booting) return <BootScreen />;
    return (
      <OfflineScreen
        message={bridgeError ?? "The connection to the ASIO4LINUX engine daemon was lost."}
        bridgeError={bridgeError}
        booting={booting}
        onRetry={() => {
          void useApp.getState().boot();
        }}
      />
    );
  }

  return (
    <div className="app-bg flex h-screen w-screen overflow-hidden">
      <Sidebar />
      <div className="relative flex min-w-0 flex-1 flex-col overflow-hidden">
        <Topbar />
        <main className="relative min-h-0 flex-1 overflow-y-auto px-7 pb-28 pt-6">
          <div key={page}>
            <PageView page={page} />
          </div>
        </main>
        <DraftBar />
        <Toasts />
      </div>
    </div>
  );
}
