#!/usr/bin/env node
/**
 * Mash Brow Official Local MCP Server (Zero-Dependency Stdio JSON-RPC 2.0)
 * Connects Antigravity or any MCP client directly to Mash Brow's Local Agent Bridge (127.0.0.1).
 * Note: Enable "Agent Control Bridge" in Mash Brow Settings first.
 */
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import readline from "node:readline";

function readConfig() {
  const baseDir =
    process.env.LOCALAPPDATA
      ? path.join(process.env.LOCALAPPDATA, "MashBrow")
      : path.join(os.homedir(), ".local", "share", "MashBrow");
  const settingsPath = path.join(baseDir, "settings.json");
  const tokenPath = path.join(baseDir, "bridge-token");
  let port = 17373;
  let token = "";
  try {
    const raw = JSON.parse(fs.readFileSync(settingsPath, "utf8"));
    if (raw.agentBridgePort) port = Number(raw.agentBridgePort);
    if (raw.agentBridgeToken) token = String(raw.agentBridgeToken);
  } catch {}
  if (!token) {
    try {
      token = fs.readFileSync(tokenPath, "utf8").trim();
    } catch {}
  }
  return { baseUrl: `http://127.0.0.1:${port}`, token };
}

async function callBridge(method, endpoint, body) {
  const { baseUrl, token } = readConfig();
  const res = await fetch(`${baseUrl}${endpoint}`, {
    method,
    headers: {
      Authorization: `Bearer ${token}`,
      "Content-Type": "application/json",
    },
    body: body ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) {
    throw new Error(
      `Mash Brow Bridge HTTP ${res.status}. Pastikan Mash Brow terbuka dan 'Agent Control Bridge' aktif di Settings.`
    );
  }
  return await res.json();
}

const TOOLS = [
  {
    name: "mashbrow_status",
    description: "Check Mash Brow local bridge connection and open tab count.",
    inputSchema: { type: "object", properties: {} },
  },
  {
    name: "mashbrow_list_tabs",
    description: "List all open tabs in Mash Brow.",
    inputSchema: { type: "object", properties: {} },
  },
  {
    name: "mashbrow_open_tab",
    description: "Open a new tab in Mash Brow.",
    inputSchema: {
      type: "object",
      properties: {
        url: { type: "string", description: "Target URL or search query" },
        activate: { type: "boolean", default: true },
      },
      required: ["url"],
    },
  },
  {
    name: "mashbrow_navigate",
    description: "Navigate the active tab in Mash Brow to a URL.",
    inputSchema: {
      type: "object",
      properties: { url: { type: "string" } },
      required: ["url"],
    },
  },
  {
    name: "mashbrow_read_page",
    description: "Read title, URL, readable text, and interactive elements from the active tab.",
    inputSchema: {
      type: "object",
      properties: { max_chars: { type: "integer", default: 12000 } },
    },
  },
  {
    name: "mashbrow_extract_links",
    description: "Extract links (PDF, ZIP, torrent, magnet, etc.) from the active tab.",
    inputSchema: {
      type: "object",
      properties: { filter: { type: "string", default: "" } },
    },
  },
  {
    name: "mashbrow_click",
    description: "Click an element on the active tab by CSS selector or visible text.",
    inputSchema: {
      type: "object",
      properties: {
        selector: { type: "string" },
        text: { type: "string" },
      },
    },
  },
  {
    name: "mashbrow_fill",
    description: "Fill an input field on the active tab by CSS selector.",
    inputSchema: {
      type: "object",
      properties: {
        selector: { type: "string" },
        value: { type: "string" },
      },
      required: ["selector", "value"],
    },
  },
  {
    name: "mashbrow_download",
    description: "Download an HTTP/HTTPS file (multi-segment) or magnet:/.torrent via Mash Brow Turbo Downloader.",
    inputSchema: {
      type: "object",
      properties: {
        url: { type: "string" },
        filename: { type: "string" },
      },
      required: ["url"],
    },
  },
  {
    name: "mashbrow_list_downloads",
    description: "List active and completed downloads in Mash Brow.",
    inputSchema: { type: "object", properties: {} },
  },
];

async function dispatchTool(name, args = {}) {
  switch (name) {
    case "mashbrow_status":
      return await callBridge("GET", "/health");
    case "mashbrow_list_tabs":
      return await callBridge("GET", "/tabs");
    case "mashbrow_open_tab":
      return await callBridge("POST", "/tabs/open", {
        url: args.url,
        activate: args.activate ?? true,
      });
    case "mashbrow_navigate":
      return await callBridge("POST", "/tabs/navigate", { url: args.url });
    case "mashbrow_read_page":
      return await callBridge("POST", "/page/read", {
        max_chars: args.max_chars ?? 12000,
      });
    case "mashbrow_extract_links":
      return await callBridge("POST", "/page/links", {
        filter: args.filter ?? "",
      });
    case "mashbrow_click":
      return await callBridge("POST", "/page/click", {
        selector: args.selector,
        text: args.text,
      });
    case "mashbrow_fill":
      return await callBridge("POST", "/page/fill", {
        selector: args.selector,
        value: args.value,
      });
    case "mashbrow_download":
      return await callBridge("POST", "/downloads/start", {
        url: args.url,
        filename: args.filename,
      });
    case "mashbrow_list_downloads":
      return await callBridge("GET", "/downloads");
    default:
      throw new Error(`Unknown tool: ${name}`);
  }
}

function send(obj) {
  process.stdout.write(JSON.stringify(obj) + "\n");
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", async (line) => {
  if (!line.trim()) return;
  let req;
  try {
    req = JSON.parse(line);
  } catch {
    return;
  }
  const { id, method, params } = req;
  if (id === undefined) return; // notification

  try {
    if (method === "initialize") {
      send({
        jsonrpc: "2.0",
        id,
        result: {
          protocolVersion: "2024-11-05",
          capabilities: { tools: {} },
          serverInfo: { name: "mashbrow-mcp", version: "0.1.0" },
        },
      });
    } else if (method === "tools/list") {
      send({ jsonrpc: "2.0", id, result: { tools: TOOLS } });
    } else if (method === "tools/call") {
      const data = await dispatchTool(params.name, params.arguments);
      send({
        jsonrpc: "2.0",
        id,
        result: { content: [{ type: "text", text: JSON.stringify(data, null, 2) }] },
      });
    } else {
      send({
        jsonrpc: "2.0",
        id,
        error: { code: -32601, message: `Method not found: ${method}` },
      });
    }
  } catch (err) {
    send({
      jsonrpc: "2.0",
      id,
      result: {
        isError: true,
        content: [{ type: "text", text: String(err?.message || err) }],
      },
    });
  }
});
