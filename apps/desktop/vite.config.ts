import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import net from "node:net";
import path from "node:path";

function socketPath(): string {
  if (process.env.A4L_SOCKET) return process.env.A4L_SOCKET;
  const runtime = process.env.A4L_RUNTIME_DIR || path.join(process.env.XDG_RUNTIME_DIR || `/run/user/${process.getuid?.() ?? 1000}`, "asio4linux");
  return path.join(runtime, "engine.sock");
}

function daemonRequest(method: string, params: unknown): Promise<{ ok: boolean; result?: unknown; error?: unknown }> {
  return new Promise((resolve) => {
    const sock = net.createConnection(socketPath());
    let buffer = "";
    let done = false;
    const finish = (value: { ok: boolean; result?: unknown; error?: unknown }) => {
      if (done) return;
      done = true;
      sock.destroy();
      resolve(value);
    };
    const timer = setTimeout(() => finish({ ok: false, error: { code: "io_error", message: "Engine daemon did not respond within 40 s." } }), 40000);
    sock.setEncoding("utf8");
    sock.on("connect", () => {
      sock.write(JSON.stringify({ type: "request", id: 1, method, params: params ?? {} }) + "\n");
    });
    sock.on("data", (chunk: string) => {
      buffer += chunk;
      let idx: number;
      while ((idx = buffer.indexOf("\n")) >= 0) {
        const line = buffer.slice(0, idx).trim();
        buffer = buffer.slice(idx + 1);
        if (!line) continue;
        try {
          const msg = JSON.parse(line);
          if (msg.type === "response" && msg.id === 1) {
            clearTimeout(timer);
            finish({ ok: !!msg.ok, result: msg.result, error: msg.error });
          }
        } catch {
          /* ignore malformed line */
        }
      }
    });
    sock.on("error", (err: Error) => {
      clearTimeout(timer);
      finish({ ok: false, error: { code: "io_error", message: `Engine daemon is not reachable at ${socketPath()} (${err.message}). Start it with \`a4l-engine daemon\`.` } });
    });
    sock.on("close", () => {
      clearTimeout(timer);
      finish({ ok: false, error: { code: "io_error", message: "Engine daemon closed the connection." } });
    });
  });
}

/**
 * Development-only bridge so the real React interface can also be exercised in
 * a browser (for example with Playwright) against the *real* running daemon.
 * It is never used by the packaged Tauri application.
 */
function engineDevBridge(): Plugin {
  return {
    name: "a4l-engine-dev-bridge",
    configureServer(server) {
      server.middlewares.use("/__a4l/rpc", (req, res) => {
        if (req.method !== "POST") {
          res.statusCode = 405;
          res.end();
          return;
        }
        let body = "";
        req.on("data", (c) => (body += c));
        req.on("end", async () => {
          try {
            const { method, params } = JSON.parse(body || "{}");
            const reply = await daemonRequest(String(method), params);
            res.setHeader("Content-Type", "application/json");
            res.end(JSON.stringify(reply));
          } catch (e) {
            res.statusCode = 500;
            res.end(JSON.stringify({ ok: false, error: { code: "internal", message: String(e) } }));
          }
        });
      });
      server.middlewares.use("/__a4l/events", (req, res) => {
        res.statusCode = 200;
        res.setHeader("Content-Type", "text/event-stream");
        res.setHeader("Cache-Control", "no-cache");
        res.setHeader("Connection", "keep-alive");
        res.flushHeaders?.();
        const sock = net.createConnection(socketPath());
        let buffer = "";
        let open = false;
        sock.setEncoding("utf8");
        sock.on("connect", () => {
          sock.write(JSON.stringify({ type: "request", id: 1, method: "subscribe", params: {} }) + "\n");
        });
        sock.on("data", (chunk: string) => {
          buffer += chunk;
          let idx: number;
          while ((idx = buffer.indexOf("\n")) >= 0) {
            const line = buffer.slice(0, idx).trim();
            buffer = buffer.slice(idx + 1);
            if (!line) continue;
            try {
              const msg = JSON.parse(line);
              if (msg.type === "response" && msg.ok) {
                open = true;
                res.write("event: ready\ndata: {}\n\n");
              } else if (msg.type === "event") {
                res.write(`data: ${JSON.stringify({ event: msg.event, data: msg.data })}\n\n`);
              }
            } catch {
              /* ignore */
            }
          }
        });
        const close = () => {
          try {
            sock.destroy();
          } catch {
            /* ignore */
          }
          if (open) res.end();
        };
        sock.on("error", () => {
          res.write(`event: bridge-error\ndata: ${JSON.stringify({ message: "Engine daemon is not reachable." })}\n\n`);
          close();
        });
        sock.on("close", close);
        req.on("close", close);
      });
    },
  };
}

export default defineConfig({
  plugins: [react(), tailwindcss(), engineDevBridge()],
  define: {
    __APP_VERSION__: JSON.stringify("0.1.0"),
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: "127.0.0.1",
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: "es2022",
    outDir: "dist",
    emptyOutDir: true,
    chunkSizeWarningLimit: 1500,
  },
});
