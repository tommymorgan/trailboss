import { afterEach, expect, test } from "bun:test";
import { rm } from "node:fs/promises";
import { existsSync, lstatSync, readFileSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import net, { createServer, type Server } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

const originalPlatform = process.platform;
const originalArgv = process.argv;
const originalCreateConnection = net.createConnection;
const originalEnvironment = {
  HERDR_ENV: process.env.HERDR_ENV,
  TRAILBOSS_OMP_IDLE_DEBOUNCE_MS: process.env.TRAILBOSS_OMP_IDLE_DEBOUNCE_MS,
  TRAILBOSS_OMP_RETRY_GRACE_MS: process.env.TRAILBOSS_OMP_RETRY_GRACE_MS,
  HERDR_PANE_ID: process.env.HERDR_PANE_ID,
  HERDR_SOCKET_PATH: process.env.HERDR_SOCKET_PATH,
  OMPCODE: process.env.OMPCODE,
};

let server: Server | undefined;
let socketPath: string | undefined;
let importCounter = 0;
const extensionHarnesses: Array<Map<string, Handler>> = [];

afterEach(async () => {
  for (const handlers of extensionHarnesses.splice(0)) {
    await handlers.get("session_shutdown")?.({}, undefined);
  }
  await new Promise<void>((resolve, reject) => {
    if (!server) {
      resolve();
      return;
    }
    server.close((error) => (error ? reject(error) : resolve()));
  });
  server = undefined;

  if (socketPath) {
    await rm(socketPath, { force: true });
    socketPath = undefined;
  }

  Object.defineProperty(process, "platform", { value: originalPlatform });
  net.createConnection = originalCreateConnection;
  process.argv = originalArgv;
  for (const [name, value] of Object.entries(originalEnvironment)) {
    if (value === undefined) {
      delete process.env[name];
    } else {
      process.env[name] = value;
    }
  }
});

const integrations = [
  { name: "Pi", modulePath: "./pi/trailboss-agent-state.ts" },
  { name: "Oh My Pi", modulePath: "./omp/trailboss-agent-state.ts" },
] as const;

const socketPlugins = [
  {
    name: "OpenCode",
    modulePath: "./opencode/trailboss-agent-state.js",
    sessionID: "opencode-session",
  },
  { name: "Kilo", modulePath: "./kilo/trailboss-agent-state.js", sessionID: "kilo-session" },
] as const;

function importFresh(modulePath: string) {
  importCounter += 1;
  return import(`${modulePath}?test=${importCounter}`);
}

type Handler = (event: unknown, context: unknown) => unknown;

function createExtensionHarness() {
  const handlers = new Map<string, Handler>();
  const eventHandlers = new Map<string, Handler>();
  extensionHarnesses.push(handlers);
  return {
    handlers,
    eventHandlers,
    pi: {
      on(event: string, handler: Handler) {
        handlers.set(event, handler);
      },
      events: {
        on(event: string, handler: Handler) {
          eventHandlers.set(event, handler);
          return () => {};
        },
      },
    },
  };
}

function configureIntegrationEnvironment(recordingSocketPath: string) {
  // Tests may run inside an OMP shell; nested-session cases opt in explicitly.
  delete process.env.OMPCODE;
  process.env.HERDR_ENV = "1";
  process.env.HERDR_SOCKET_PATH = recordingSocketPath;
  process.env.HERDR_PANE_ID = "test:p1";
}

function captureConnectionEndpoint() {
  let connectedEndpoint: unknown;
  net.createConnection = ((...args: unknown[]) => {
    connectedEndpoint = args[0];
    return Reflect.apply(originalCreateConnection, net, args);
  }) as typeof net.createConnection;
  return () => connectedEndpoint;
}

async function startRecordingServer(name: string): Promise<unknown[]> {
  const recordingSocketPath = join(tmpdir(), `trailboss-${name}-${process.pid}.sock`);
  socketPath = recordingSocketPath;
  await rm(recordingSocketPath, { force: true });

  const requests: unknown[] = [];
  const recordingServer = createServer((socket) => {
    let input = "";
    socket.setEncoding("utf8");
    socket.on("data", (chunk) => {
      input += chunk;
      const newline = input.indexOf("\n");
      if (newline === -1) {
        return;
      }
      requests.push(JSON.parse(input.slice(0, newline)));
      socket.end("{}\n");
    });
  });
  server = recordingServer;
  await new Promise<void>((resolve, reject) => {
    recordingServer.once("error", reject);
    recordingServer.listen(originalPlatform === "win32" ? `\\\\.\\pipe\\${recordingSocketPath}` : recordingSocketPath, resolve);
  });
  configureIntegrationEnvironment(recordingSocketPath);
  return requests;
}

for (const socketPlugin of socketPlugins) {
  test(`${socketPlugin.name} maps the Windows socket marker path to a named pipe endpoint`, async () => {
    const markerPath = `trailboss-${socketPlugin.name.toLowerCase()}-${process.pid}.sock`;
    configureIntegrationEnvironment(markerPath);
    Object.defineProperty(process, "platform", { value: "win32" });
    const connectedEndpoint = captureConnectionEndpoint();

    process.argv = ["bun", "/$bunfs/root/src/index.js", "run"];
    const { TrailbossAgentStatePlugin } = await importFresh(socketPlugin.modulePath);
    const plugin = await TrailbossAgentStatePlugin();
    await plugin.event({
      event: {
        type: "session.updated",
        properties: { sessionID: socketPlugin.sessionID },
      },
    });

    expect(connectedEndpoint()).toBe(`\\\\.\\pipe\\${markerPath}`);
  });
}

test("OpenCode stays disabled without the Trailboss socket environment", async () => {
  process.env.HERDR_ENV = "1";
  process.env.HERDR_PANE_ID = "test:p1";
  delete process.env.HERDR_SOCKET_PATH;

  const { TrailbossAgentStatePlugin } = await importFresh("./opencode/trailboss-agent-state.js");

  expect(await TrailbossAgentStatePlugin()).toEqual({});
});

for (const integration of integrations) {
  test(`${integration.name} maps the Windows socket marker path to a named pipe endpoint`, async () => {
    const markerPath = `trailboss-${integration.name.toLowerCase().replaceAll(" ", "-")}-${process.pid}.sock`;
    configureIntegrationEnvironment(markerPath);
    Object.defineProperty(process, "platform", { value: "win32" });
    const connectedEndpoint = captureConnectionEndpoint();
    const { handlers, pi } = createExtensionHarness();

    const { default: install } = await importFresh(integration.modulePath);
    install(pi);
    await handlers.get("session_start")?.(
      { reason: "startup" },
      {
        hasUI: true,
        mode: "tui",
        isIdle: () => true,
        sessionManager: {
          getSessionFile: () => undefined,
          getSessionId: () => "test-session",
        },
      },
    );

    expect(connectedEndpoint()).toBe(`\\\\.\\pipe\\${markerPath}`);
  });

  test(`${integration.name} reload preserves working state when the agent is active`, async () => {
    const requests = await startRecordingServer(
      integration.name.toLowerCase().replaceAll(" ", "-"),
    );
    const { handlers, pi } = createExtensionHarness();

    const { default: install } = await importFresh(integration.modulePath);
    install(pi);

    const sessionStart = handlers.get("session_start");
    expect(sessionStart).toBeDefined();
    await sessionStart?.(
      { reason: "reload" },
      {
        hasUI: true,
        mode: "tui",
        isIdle: () => false,
        sessionManager: {
          getSessionFile: () => undefined,
          getSessionId: () => undefined,
        },
      },
    );

    const reportedState = () => {
      for (const request of requests) {
        if (!isRecord(request) || request.method !== "pane.report_agent") {
          continue;
        }
        const params = request.params;
        if (isRecord(params) && typeof params.state === "string") {
          return params.state;
        }
      }
      return undefined;
    };

    const deadline = Date.now() + 1_000;
    while (Date.now() < deadline && reportedState() === undefined) {
      await Bun.sleep(5);
    }

    expect(reportedState()).toBe("working");
  });
}

test("OMP ignores nested sessions launched inside another OMP shell", async () => {
  const requests = await startRecordingServer("omp-nested");
  process.env.OMPCODE = "1";
  const { handlers, pi } = createExtensionHarness();

  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(pi);

  // OMP sets OMPCODE on every shell it spawns. A nested `omp` inherits it and
  // must not claim the pane's session for its short-lived conversation.
  expect(handlers.size).toBe(0);
  await handlers.get("session_start")?.(
    { reason: "startup" },
    {
      hasUI: true,
      isIdle: () => true,
      sessionManager: {
        getSessionFile: () => "/tmp/omp-nested.jsonl",
        getSessionId: () => "omp-nested",
      },
    },
  );
  await Bun.sleep(25);

  expect(requests).toEqual([]);
});

// v17 regression coverage: a nested `omp` launched directly by the pane's root
// agent (no OMPCODE shell marker) must stay silent, while a genuine root whose
// omp ancestor sits beyond the pane context must keep publishing. Both cases
// drive the real reporter from real subprocesses; the recording server in this
// process observes the wire. Synchronization is a stdin/stdout handshake on
// actual wire observations; the nested child returns naturally so its pending
// reporter sockets hold its event loop open until the recorder ACKs every
// queued report, making its clean exit the drain checkpoint.
const ompAncestorHarnessSource = `
import fs from "node:fs";

const role = process.argv[2];
const reporterPath = process.argv[3];

function contextFor(sessionFile, idle) {
  return {
    hasUI: true,
    isIdle: () => idle,
    sessionManager: {
      getSessionFile: () => sessionFile,
      getSessionId: () => sessionFile,
    },
  };
}

function renameToOmp() {
  fs.writeFileSync("/proc/self/comm", "omp");
  if (fs.readFileSync("/proc/self/comm", "utf8").trim() !== "omp") {
    console.error("failed to name process omp");
    process.exit(2);
  }
}

function readLines(stream) {
  const decoder = new TextDecoder();
  let buffer = "";
  let ended = false;
  const pending = [];
  const waiters = [];
  const deliver = (line) => {
    const waiter = waiters.shift();
    if (waiter) waiter.resolve(line);
    else pending.push(line);
  };
  void (async () => {
    for await (const chunk of stream) {
      buffer += decoder.decode(chunk, { stream: true });
      let index;
      while ((index = buffer.indexOf("\\n")) !== -1) {
        deliver(buffer.slice(0, index));
        buffer = buffer.slice(index + 1);
      }
    }
    ended = true;
    for (const waiter of waiters.splice(0)) waiter.resolve(null);
  })();
  return () => {
    const queued = pending.shift();
    if (queued !== undefined) return Promise.resolve(queued);
    if (ended) return Promise.resolve(null);
    const { promise, resolve } = Promise.withResolvers();
    waiters.push({ resolve });
    return promise;
  };
}

async function awaitCommand(nextCommand, expected) {
  const timeout = setTimeout(() => process.exit(5), 15_000);
  const line = await nextCommand();
  clearTimeout(timeout);
  if (line !== expected) process.exit(4);
}

async function installReporter() {
  // Dynamic import: the reporter path arrives at runtime as an argv value.
  const handlers = new Map();
  const pi = {
    on: (event, handler) => handlers.set(event, handler),
    events: { on: () => {} },
  };
  const { default: install } = await import(reporterPath);
  install(pi);
  return handlers;
}

async function shutdownReporter(handlers) {
  await handlers.get("session_shutdown")?.({}, undefined);
}

async function runPaneRoot(sessionFile) {
  renameToOmp();
  const handlers = await installReporter();
  const nextCommand = readLines(process.stdin);
  await handlers.get("session_start")?.({ reason: "startup" }, contextFor(sessionFile, false));
  process.stdout.write("root-started\\n");
  await awaitCommand(nextCommand, "nest");

  // Nested child: launched directly by this omp process, OMPCODE unset, same
  // pane context and the SAME session ref as the root. It dies mid-waiting,
  // like a short-lived nested conversation. It returns naturally, so its
  // pending reporter sockets hold its event loop open until the recorder ACKs
  // every queued report; awaiting its clean exit is the drain checkpoint.
  const child = Bun.spawn(
    [process.execPath, import.meta.path, "nested-child", reporterPath, sessionFile],
    { stdin: "ignore", stdout: "ignore", stderr: "inherit" },
  );
  if ((await child.exited) !== 0) process.exit(3);
  process.stdout.write("child-exited\\n");

  await awaitCommand(nextCommand, "finish");
  await handlers.get("agent_end")?.({}, contextFor(sessionFile, true));
  process.stdout.write("idle-requested\\n");
  await awaitCommand(nextCommand, "stop");
  await shutdownReporter(handlers);
  process.exit(0);
}

async function runNestedChild(sessionFile) {
  const handlers = await installReporter();
  const ctx = contextFor(sessionFile, true);
  // Every callback is optional: a correctly silenced reporter registers none.
  await handlers.get("session_start")?.({ reason: "startup" }, ctx);
  await handlers.get("agent_start")?.({}, ctx);
  // The nested conversation dies while waiting on a user question.
  await handlers.get("tool_execution_start")?.(
    { toolName: "ask", args: { questions: [{ question: "nested child question" }] } },
    ctx,
  );
  await shutdownReporter(handlers);
}

async function runOuterOmp() {
  // An omp ancestor beyond the pane boundary: its initial environment holds a
  // different Trailboss context, like the Core that overwrote the pane values
  // when spawning the pane root below it.
  const [paneSocketPath, paneId, sessionFile] = process.argv.slice(4);
  renameToOmp();
  const env = {
    ...process.env,
    HERDR_ENV: "1",
    HERDR_SOCKET_PATH: paneSocketPath,
    HERDR_PANE_ID: paneId,
  };
  delete env.OMPCODE;
  const child = Bun.spawn(
    [process.execPath, import.meta.path, "genuine-root", reporterPath, sessionFile],
    { env, stdin: "inherit", stdout: "inherit", stderr: "inherit" },
  );
  if ((await child.exited) !== 0) process.exit(3);
  process.exit(0);
}

async function runGenuineRoot(sessionFile) {
  renameToOmp();
  const handlers = await installReporter();
  const nextCommand = readLines(process.stdin);
  await handlers.get("session_start")?.({ reason: "startup" }, contextFor(sessionFile, false));
  process.stdout.write("root-started\\n");
  await awaitCommand(nextCommand, "finish");
  await handlers.get("agent_end")?.({}, contextFor(sessionFile, true));
  process.stdout.write("idle-requested\\n");
  await awaitCommand(nextCommand, "stop");
  await shutdownReporter(handlers);
  process.exit(0);
}

if (role === "pane-root") await runPaneRoot(process.argv[4]);
if (role === "nested-child") await runNestedChild(process.argv[4]);
if (role === "outer-omp") await runOuterOmp();
if (role === "genuine-root") await runGenuineRoot(process.argv[4]);
`;

function writeOmpAncestorHarnessScript(): string {
  const scriptPath = join(tmpdir(), `trailboss-omp-ancestor-harness-${process.pid}.ts`);
  writeFileSync(scriptPath, ompAncestorHarnessSource);
  return scriptPath;
}

function ompAncestorSpawnEnv(overrides: NodeJS.ProcessEnv = {}): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    TRAILBOSS_OMP_IDLE_DEBOUNCE_MS: "25",
    ...overrides,
  };
  delete env.OMPCODE;
  return env;
}

function readSpawnLines(stream: unknown) {
  const decoder = new TextDecoder();
  let buffer = "";
  let ended = false;
  const pending: string[] = [];
  const waiters: Array<{ resolve: (line: string | null) => void }> = [];
  const deliver = (line: string) => {
    const waiter = waiters.shift();
    if (waiter) waiter.resolve(line);
    else pending.push(line);
  };
  void (async () => {
    for await (const chunk of stream as AsyncIterable<Uint8Array>) {
      buffer += decoder.decode(chunk, { stream: true });
      let index: number;
      while ((index = buffer.indexOf("\n")) !== -1) {
        deliver(buffer.slice(0, index));
        buffer = buffer.slice(index + 1);
      }
    }
    ended = true;
    for (const waiter of waiters.splice(0)) waiter.resolve(null);
  })();
  return () => {
    const queued = pending.shift();
    if (queued !== undefined) return Promise.resolve(queued);
    if (ended) return Promise.resolve<string | null>(null);
    const { promise, resolve } = Promise.withResolvers<string | null>();
    waiters.push({ resolve });
    return promise;
  };
}

function withDeadline<T>(promise: Promise<T>, label: string, timeoutMs = 5_000): Promise<T> {
  const { promise: timeout, reject } = Promise.withResolvers<T>();
  setTimeout(() => reject(new Error(`timed out waiting for ${label}`)), timeoutMs).unref?.();
  return Promise.race([promise, timeout]);
}

test.skipIf(process.platform !== "linux")(
  "OMP nested child with an omp ancestor in the same pane context never publishes over the root session",
  async () => {
    const requests = await startRecordingServer("omp-ancestor-nested");
    const sessionFile = "/tmp/omp-ancestor-nested-session.jsonl";
    const scriptPath = writeOmpAncestorHarnessScript();
    const root = Bun.spawn(
      [
        process.execPath,
        scriptPath,
        "pane-root",
        join(import.meta.dir, "omp", "trailboss-agent-state.ts"),
        sessionFile,
      ],
      { env: ompAncestorSpawnEnv(), stdin: "pipe", stdout: "pipe", stderr: "inherit" },
    );
    try {
      const nextMarker = readSpawnLines(root.stdout);
      expect(await withDeadline(nextMarker(), "pane root start marker")).toBe("root-started");
      // The pane root's Working must be on the wire before the child exists.
      await waitFor(() => requestStates(requests).includes("working"));
      root.stdin.write("nest\n");
      await root.stdin.flush?.();
      // The child's clean exit proves its report queue drained.
      expect(await withDeadline(nextMarker(), "nested child exit marker")).toBe("child-exited");
      root.stdin.write("finish\n");
      await root.stdin.flush?.();
      expect(await withDeadline(nextMarker(), "root idle marker")).toBe("idle-requested");
      await waitFor(() => {
        const states = requestStates(requests);
        return states.length >= 2 && states[states.length - 1] === "idle";
      });
      root.stdin.write("stop\n");
      await root.stdin.flush?.();
      expect(await withDeadline(root.exited, "pane root exit")).toBe(0);
    } finally {
      if (root.exitCode === null) root.kill();
      await root.exited;
      await rm(scriptPath, { force: true });
    }
    expect(root.exitCode).toBe(0);

    // Consumer lifecycle view: the pane shows the root's Working and, only
    // after the nested child exited cleanly, the root's Idle. The child's own
    // session claim (same ref as the root), ask Waiting and Idle must never
    // surface.
    expect(requestStates(requests)).toEqual(["working", "idle"]);
  },
);

test.skipIf(process.platform !== "linux")(
  "OMP genuine root still publishes working and idle when its omp ancestor is outside the pane context",
  async () => {
    const requests = await startRecordingServer("omp-ancestor-outer");
    const recordingSocketPath = socketPath;
    if (!recordingSocketPath) throw new Error("recording server did not start");
    const sessionFile = "/tmp/omp-genuine-outer-session.jsonl";
    const scriptPath = writeOmpAncestorHarnessScript();
    const outer = Bun.spawn(
      [
        process.execPath,
        scriptPath,
        "outer-omp",
        join(import.meta.dir, "omp", "trailboss-agent-state.ts"),
        recordingSocketPath,
        "test:p1",
        sessionFile,
      ],
      {
        env: ompAncestorSpawnEnv({
          HERDR_SOCKET_PATH: join(tmpdir(), `trailboss-omp-outer-context-${process.pid}.sock`),
          HERDR_PANE_ID: "outer:p9",
        }),
        stdin: "pipe",
        stdout: "pipe",
        stderr: "inherit",
      },
    );
    try {
      const nextMarker = readSpawnLines(outer.stdout);
      expect(await withDeadline(nextMarker(), "genuine root start marker")).toBe("root-started");
      await waitFor(() => requestStates(requests).includes("working"));
      outer.stdin.write("finish\n");
      await outer.stdin.flush?.();
      expect(await withDeadline(nextMarker(), "genuine root idle marker")).toBe("idle-requested");
      await waitFor(() => {
        const states = requestStates(requests);
        return states.length >= 2 && states[states.length - 1] === "idle";
      });
      outer.stdin.write("stop\n");
      await outer.stdin.flush?.();
      expect(await withDeadline(outer.exited, "outer ancestor exit")).toBe(0);
    } finally {
      if (outer.exitCode === null) outer.kill();
      await outer.exited;
      await rm(scriptPath, { force: true });
    }
    expect(outer.exitCode).toBe(0);
    expect(requestStates(requests)).toEqual(["working", "idle"]);
  },
);

test("OMP accepts POSIX and Windows session paths", async () => {
  const { isAbsoluteSessionPath } = await importFresh("./omp/trailboss-agent-state.ts");

  expect(isAbsoluteSessionPath("/tmp/omp-session.jsonl")).toBe(true);
  expect(isAbsoluteSessionPath("C:\\Users\\User\\.omp\\agent\\sessions\\omp-session.jsonl")).toBe(
    true,
  );
  expect(isAbsoluteSessionPath("C:/Users/User/.omp/agent/sessions/omp-session.jsonl")).toBe(true);
  expect(isAbsoluteSessionPath("relative/omp-session.jsonl")).toBe(false);
});

test("Pi reports a Windows session path", async () => {
  const requests = await startRecordingServer("pi-windows-session-path");
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const sessionPath = "C:\\Users\\User\\.pi\\agent\\sessions\\pi-session.jsonl";
  await handlers.get("session_start")?.(
    { reason: "startup" },
    {
      ...piContext(() => true),
      sessionManager: {
        getSessionFile: () => sessionPath,
        getSessionId: () => "pi-session",
      },
    },
  );
  await waitFor(() => requests.length === 2);

  expect(requests.map(requestSessionPath)).toEqual([sessionPath, sessionPath]);
});

test("Pi reports idle only after the agent settles", async () => {
  const requests = await startRecordingServer("pi-settled");
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  expect(completionHandlers(handlers)).toEqual(["agent_settled"]);
  let idle = true;
  const context = piContext(() => idle);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  await waitFor(() => requestStates(requests).length === 1);

  idle = false;
  handlers.get("agent_start")?.({}, context);
  await waitFor(() => requestStates(requests).length === 2);
  expect(requestStates(requests)).toEqual(["idle", "working"]);
  expect(handlers.has("agent_end")).toBe(false);

  const requestCountBeforeStaleSettlement = requests.length;
  handlers.get("agent_settled")?.({}, context);
  await Bun.sleep(25);
  expect(requests).toHaveLength(requestCountBeforeStaleSettlement);
  expect(requestStates(requests)).toEqual(["idle", "working"]);

  idle = true;
  handlers.get("agent_settled")?.({}, context);
  await waitFor(() => requestStates(requests).length === 3);
  expect(requestStates(requests)).toEqual(["idle", "working", "idle"]);
});

test("Pi reports a question for the user until the user answers", async () => {
  const requests = await startRecordingServer("pi-question");
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  let idle = true;
  let reply = "";
  const context = {
    ...piContext(() => idle),
    sessionManager: {
      getSessionFile: () => undefined,
      getSessionId: () => undefined,
      getBranch: () => [
        { type: "message", message: { role: "user", content: "build it?" } },
        { type: "message", message: { role: "assistant", content: [{ type: "text", text: reply }] } },
      ],
    },
  };
  const reports = () =>
    requests
      .filter((request) => isRecord(request) && request.method === "pane.report_agent")
      .map((request) => [requestState(request), (request as { params: { message?: string } }).params.message]);
  const turn = async (text: string, count: number) => {
    idle = false;
    handlers.get("agent_start")?.({}, context);
    reply = text;
    idle = true;
    handlers.get("agent_settled")?.({}, context);
    await waitFor(() => reports().length === count);
  };
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  await waitFor(() => reports().length === 1);

  await turn("Built and staged.\n\nShould I start building it now?\n\nNov 18, 2026 2:54:00 PM CST", 3);
  expect(reports().at(-1)).toEqual(["waiting", "question"]);
  handlers.get("input")?.({ text: "yes", source: "interactive" }, context);
  await waitFor(() => reports().length === 4);
  expect(reports().at(-1)).toEqual(["idle", undefined]);

  await turn("Done. Nothing is needed from you.", 6);
  expect(reports().at(-1)).toEqual(["idle", undefined]);

  await turn("Install it now?\n\nWed Nov 18 02:54:00 PM CST 2026", 8);
  expect(reports().at(-1)).toEqual(["waiting", "question"]);
});

test("Pi keeps a reply request pending when background work wakes the agent, until the user answers", async () => {
  const requests = await startRecordingServer("pi-reply-request-wake");
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  let idle = true;
  let reply = "";
  const context = {
    ...piContext(() => idle),
    sessionManager: {
      getSessionFile: () => undefined,
      getSessionId: () => undefined,
      getBranch: () => [{ type: "message", message: { role: "assistant", content: [{ type: "text", text: reply }] } }],
    },
  };
  const reports = () =>
    requests
      .filter((request) => isRecord(request) && request.method === "pane.report_agent")
      .map((request) => [requestState(request), (request as { params: { message?: string } }).params.message]);
  const waitForReport = (expected: unknown[]) =>
    waitFor(() => JSON.stringify(reports().at(-1)) === JSON.stringify(expected));
  const start = async () => {
    idle = false;
    handlers.get("agent_start")?.({}, context);
    await waitForReport(["working", undefined]);
  };
  const settle = (text: string, event: Record<string, unknown> = {}) => {
    reply = text;
    idle = true;
    handlers.get("agent_settled")?.(event, context);
  };
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  await waitForReport(["idle", undefined]);

  await start();
  settle("Drafts ready.\n\n**Next:** reply with three answers: \"post\" or \"edit\" for the Carl reply, then one letter for each decision. Example: \"post, A, A\".\n\nMon Nov 30 2026, CST");
  await waitForReport(["waiting", "question"]);

  // A background worker finishes and wakes the agent; the user has not answered.
  handlers.get("input")?.({ text: "worker done", source: "extension" }, context);
  await start();
  settle("The worker finished. Its results are in the report.");
  await waitForReport(["waiting", "question"]);

  // A non-human wake that is aborted keeps the request too.
  await start();
  settle("", { aborted: true });
  await waitForReport(["waiting", "question"]);

  handlers.get("input")?.({ text: "post, A, A", source: "interactive" }, context);
  await waitForReport(["idle", undefined]);
  await start();
  settle("Posted.");
  await waitForReport(["idle", undefined]);

  // A human turn that is aborted clears the request.
  await start();
  settle("Pick one: A or B.");
  await waitForReport(["waiting", "question"]);
  handlers.get("input")?.({ text: "stop" }, context);
  await start();
  settle("", { aborted: true });
  await waitForReport(["idle", undefined]);

  // A new root session clears the request.
  await start();
  settle("Pick one: A or B.");
  await waitForReport(["waiting", "question"]);
  await handlers.get("session_start")?.({ reason: "new" }, context);
  await waitForReport(["idle", undefined]);
});

test("Pi clears a reply request when the user answers through the restricted app submit", async () => {
  const requests = await startRecordingServer("pi-reply-request-app-answer");
  const harness = createExtensionHarness();
  const { handlers } = harness;
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  let idle = true;
  let reply = "";
  const context = {
    hasUI: true,
    mode: "tui",
    isIdle: () => idle,
    hasPendingMessages: () => false,
    sessionManager: {
      getSessionFile: () => piRequest.session_path,
      getSessionId: () => "a",
      getLeafId: () => null,
      getEntry: () => undefined,
      getBranch: () => [{ type: "message", message: { role: "assistant", content: [{ type: "text", text: reply }] } }],
    },
  };
  const sent: string[] = [];
  install({
    ...harness.pi,
    // Pi 1.7.0 delivers pi.sendUserMessage as input with source "extension".
    sendUserMessage: (text: string) => {
      sent.push(text);
      handlers.get("input")?.({ text, source: "extension" }, context);
    },
  });
  const reports = () =>
    requests
      .filter((request) => isRecord(request) && request.method === "pane.report_agent")
      .map((request) => [requestState(request), (request as { params: { message?: string } }).params.message]);
  const waitForReport = (expected: unknown[]) =>
    waitFor(() => JSON.stringify(reports().at(-1)) === JSON.stringify(expected));
  const grantPath = `/tmp/trailboss-pi-control-${process.geteuid?.()}/${process.pid}.restricted-app.json`;
  const stat = readFileSync("/proc/self/stat", "utf8");
  try {
    await handlers.get("session_start")?.({ reason: "startup" }, context);
    await waitForReport(["idle", undefined]);
    rmSync(grantPath, { force: true });
    writeFileSync(grantPath, JSON.stringify({
      version: 1, pid: process.pid, proc_start_ticks: stat.slice(stat.lastIndexOf(")") + 2).split(/\s+/)[19],
      terminal_id: "app-terminal", conversation_id: "a", session_path: piRequest.session_path,
    }), { mode: 0o600 });

    idle = false;
    handlers.get("agent_start")?.({}, context);
    await waitForReport(["working", undefined]);
    reply = "Drafts ready.\n\nReply with A or B.";
    idle = true;
    handlers.get("agent_settled")?.({}, context);
    await waitForReport(["waiting", "question"]);

    const conversationRequest = (operation: string, params: Record<string, unknown>) => piControlRequest({
      ...piRequest, operation: `conversation_${operation}`, terminal_id: "app-terminal", request_id: operation, params,
    }) as Promise<{ result: Record<string, unknown> }>;
    const { result: metadata } = await conversationRequest("read", { terminal_id: "app-terminal", max_bytes: 0 });
    const submitted = await conversationRequest("submit", {
      binding: metadata.binding, reporter_epoch: metadata.reporter_epoch, context_epoch: metadata.context_epoch,
      input_id: "answer-1", text: "A", reply_style: "brief",
    });
    expect(submitted.result).toMatchObject({ status: "accepted_by_reporter" });
    expect(sent).toHaveLength(1);
    await waitForReport(["idle", undefined]);

    idle = false;
    handlers.get("agent_start")?.({}, context);
    await waitForReport(["working", undefined]);
    reply = "Posted A.";
    idle = true;
    handlers.get("agent_settled")?.({}, context);
    await waitForReport(["idle", undefined]);
  } finally {
    rmSync(grantPath, { force: true });
  }
});

test("Pi ignores RPC sessions even when UI APIs are available", async () => {
  const requests = await startRecordingServer("pi-rpc");
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = {
    ...piContext(() => true),
    hasUI: true,
    mode: "rpc",
  };
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  handlers.get("agent_start")?.({}, context);
  handlers.get("agent_settled")?.({}, context);
  await Bun.sleep(25);

  expect(requests).toEqual([]);
});

test("Pi settlement preserves the blocked event's waiting precedence", async () => {
  const requests = await startRecordingServer("pi-settled-blocked");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  let idle = true;
  const context = piContext(() => idle);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  await waitFor(() => requestStates(requests).length === 1);
  idle = false;
  handlers.get("agent_start")?.({}, context);
  await waitFor(() => requestStates(requests).length === 2);
  eventHandlers.get("herdr:blocked")?.({ active: true, label: "approval" }, context);
  await waitFor(() => requestStates(requests).length === 3);

  idle = true;
  handlers.get("agent_settled")?.({}, context);
  await Bun.sleep(25);
  expect(requestStates(requests)).toEqual(["idle", "working", "waiting"]);

  eventHandlers.get("herdr:blocked")?.({ active: false }, context);
  await waitFor(() => requestStates(requests).length === 4);
  expect(requestStates(requests)).toEqual(["idle", "working", "waiting", "idle"]);
});

test("Pi reports waiting while background runs are active and idle once they finish", async () => {
  const requests = await startRecordingServer("pi-background-waiting");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = piContext(() => true);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  await waitFor(() => requestStates(requests).length === 1);

  eventHandlers.get("herdr:busy")?.({ active: true, label: "⏳ 1 subagent (worker)" }, context);
  await waitFor(() => requestStates(requests).length === 2);
  expect(requestStateMessages(requests)).toEqual([
    ["idle", undefined],
    ["waiting", "awaiting background work"],
  ]);

  eventHandlers.get("herdr:busy")?.({ active: false }, context);
  await waitFor(() => requestStates(requests).length === 3);
  expect(requestStates(requests)).toEqual(["idle", "waiting", "idle"]);
});

test("Pi reports a condition-monitor-only wait apart from background work and idle once it ends", async () => {
  const requests = await startRecordingServer("pi-monitor-waiting");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = piContext(() => true);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  await waitFor(() => requestStates(requests).length === 1);

  // condition-monitor raises herdr:busy without a label; pi-subagents always labels its raise.
  eventHandlers.get("herdr:busy")?.({ active: true }, context);
  await waitFor(() => requestStates(requests).length === 2);
  expect(requestStateMessages(requests)).toEqual([
    ["idle", undefined],
    ["waiting", "awaiting condition monitor"],
  ]);

  eventHandlers.get("herdr:busy")?.({ active: false }, context);
  await waitFor(() => requestStates(requests).length === 3);
  expect(requestStateMessages(requests)).toEqual([
    ["idle", undefined],
    ["waiting", "awaiting condition monitor"],
    ["idle", undefined],
  ]);
});

test("Pi reports background work while a subagent runs beside a condition monitor", async () => {
  const requests = await startRecordingServer("pi-monitor-and-subagent");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = piContext(() => true);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  eventHandlers.get("herdr:busy")?.({ active: true }, context);
  await waitFor(() => requestStateMessages(requests).at(-1)?.[1] === "awaiting condition monitor");

  eventHandlers.get("herdr:busy")?.({ active: true, label: "⏳ 1 subagent (worker)" }, context);
  await waitFor(() => requestStateMessages(requests).at(-1)?.[1] === "awaiting background work");

  // A subagent label change releases and re-raises in one tick; the monitor stays held.
  eventHandlers.get("herdr:busy")?.({ active: false }, context);
  eventHandlers.get("herdr:busy")?.({ active: true, label: "⏳ 2 subagents (worker, scout)" }, context);
  await Bun.sleep(25);
  expect(requestStateMessages(requests).at(-1)).toEqual(["waiting", "awaiting background work"]);

  // Releases carry no owner, so a release while both are held is read as the subagent's.
  eventHandlers.get("herdr:busy")?.({ active: false }, context);
  await waitFor(() => requestStateMessages(requests).at(-1)?.[1] === "awaiting condition monitor");

  eventHandlers.get("herdr:busy")?.({ active: false }, context);
  await waitFor(() => requestStates(requests).at(-1) === "idle");
  expect(requestStateMessages(requests)).toEqual([
    ["idle", undefined],
    ["waiting", "awaiting condition monitor"],
    ["waiting", "awaiting background work"],
    ["waiting", "awaiting condition monitor"],
    ["idle", undefined],
  ]);
});

test("Pi parent turn outranks background waiting", async () => {
  const requests = await startRecordingServer("pi-background-turn");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  let idle = true;
  const context = piContext(() => idle);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  eventHandlers.get("herdr:busy")?.({ active: true, label: "⏳ 1 subagent (worker)" }, context);
  await waitFor(() => requestStates(requests).at(-1) === "waiting");

  idle = false;
  handlers.get("agent_start")?.({}, context);
  await waitFor(() => requestStates(requests).at(-1) === "working");

  idle = true;
  handlers.get("agent_settled")?.({}, context);
  await waitFor(() => requestStates(requests).at(-1) === "waiting");
  expect(requestStateMessages(requests).slice(-3)).toEqual([
    ["waiting", "awaiting background work"],
    ["working", undefined],
    ["waiting", "awaiting background work"],
  ]);
});

test("Pi blocked event reports waiting over background waiting", async () => {
  const requests = await startRecordingServer("pi-background-blocked");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = piContext(() => true);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  eventHandlers.get("herdr:busy")?.({ active: true, label: "⏳ 1 subagent (worker)" }, context);
  await waitFor(() => requestStates(requests).at(-1) === "waiting");

  eventHandlers.get("herdr:blocked")?.({ active: true, label: "approval" }, context);
  await waitFor(() => requestStateMessages(requests).at(-1)?.[1] === "approval");

  eventHandlers.get("herdr:blocked")?.({ active: false }, context);
  await waitFor(() => requestStateMessages(requests).at(-1)?.[1] === "awaiting background work");
  expect(requestStateMessages(requests).slice(-3)).toEqual([
    ["waiting", "awaiting background work"],
    ["waiting", "approval"],
    ["waiting", "awaiting background work"],
  ]);
});

for (const kind of ["confirm", "select", "input", "editor"]) {
  test(`Pi reports waiting on a ${kind} prompt until it is answered`, async () => {
    const requests = await startRecordingServer(`pi-prompt-${kind}`);
    const { handlers, pi } = createExtensionHarness();
    const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
    install(pi);

    let idle = true;
    const context = piContext(() => idle);
    await handlers.get("session_start")?.({ reason: "startup" }, context);
    idle = false;
    handlers.get("agent_start")?.({}, context);
    await waitFor(() => requestStates(requests).at(-1) === "working");

    handlers.get("ui_prompt_start")?.({ kind, title: "Claude hook approval" }, context);
    await waitFor(() => requestStates(requests).at(-1) === "waiting");
    handlers.get("ui_prompt_end")?.({ kind }, context);
    await waitFor(() => requestStates(requests).at(-1) === "working");
    expect(requestStateMessages(requests).slice(-3)).toEqual([
      ["working", undefined],
      ["waiting", "prompt"],
      ["working", undefined],
    ]);
  });
}

test("Pi ignores a custom screen prompt", async () => {
  const requests = await startRecordingServer("pi-prompt-custom");
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = piContext(() => true);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  await waitFor(() => requestStates(requests).length === 1);

  handlers.get("ui_prompt_start")?.({ kind: "custom" }, context);
  await Bun.sleep(25);
  handlers.get("ui_prompt_end")?.({ kind: "custom" }, context);
  await Bun.sleep(25);
  expect(requestStateMessages(requests)).toEqual([["idle", undefined]]);
});

test("Pi prompt outranks background waiting", async () => {
  const requests = await startRecordingServer("pi-prompt-background");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = piContext(() => true);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  eventHandlers.get("herdr:busy")?.({ active: true, label: "⏳ 1 subagent (worker)" }, context);
  await waitFor(() => requestStates(requests).at(-1) === "waiting");

  handlers.get("ui_prompt_start")?.({ kind: "confirm" }, context);
  await waitFor(() => requestStateMessages(requests).at(-1)?.[1] === "prompt");
  handlers.get("ui_prompt_end")?.({}, context);
  await waitFor(() => requestStateMessages(requests).at(-1)?.[1] === "awaiting background work");
  expect(requestStateMessages(requests).slice(-3)).toEqual([
    ["waiting", "awaiting background work"],
    ["waiting", "prompt"],
    ["waiting", "awaiting background work"],
  ]);
});

test("Pi prompt while idle returns to idle", async () => {
  const requests = await startRecordingServer("pi-prompt-idle");
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = piContext(() => true);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  await waitFor(() => requestStates(requests).length === 1);

  handlers.get("ui_prompt_start")?.({ kind: "select" }, context);
  await waitFor(() => requestStates(requests).at(-1) === "waiting");
  handlers.get("ui_prompt_end")?.({}, context);
  await waitFor(() => requestStates(requests).at(-1) === "idle");
  expect(requestStateMessages(requests)).toEqual([
    ["idle", undefined],
    ["waiting", "prompt"],
    ["idle", undefined],
  ]);
});

test("Pi settlement clears a prompt whose start arrived after its end", async () => {
  const requests = await startRecordingServer("pi-prompt-late-start");
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  let idle = true;
  const context = piContext(() => idle);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  idle = false;
  handlers.get("agent_start")?.({}, context);
  await waitFor(() => requestStates(requests).at(-1) === "working");

  handlers.get("ui_prompt_end")?.({ kind: "confirm" }, context);
  handlers.get("ui_prompt_start")?.({ kind: "confirm" }, context);
  await waitFor(() => requestStateMessages(requests).at(-1)?.[1] === "prompt");

  idle = true;
  handlers.get("agent_settled")?.({}, context);
  await waitFor(() => requestStates(requests).at(-1) === "idle");
  expect(requestStateMessages(requests).slice(-3)).toEqual([
    ["working", undefined],
    ["waiting", "prompt"],
    ["idle", undefined],
  ]);
});

test("Pi blocked event outranks an open prompt and the prompt returns after it clears", async () => {
  const requests = await startRecordingServer("pi-prompt-blocked");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = piContext(() => true);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  await waitFor(() => requestStates(requests).length === 1);

  handlers.get("ui_prompt_start")?.({ kind: "confirm" }, context);
  await waitFor(() => requestStateMessages(requests).at(-1)?.[1] === "prompt");
  eventHandlers.get("herdr:blocked")?.({ active: true, label: "approval" }, context);
  await waitFor(() => requestStateMessages(requests).at(-1)?.[1] === "approval");
  eventHandlers.get("herdr:blocked")?.({ active: false }, context);
  await waitFor(() => requestStateMessages(requests).length === 4);
  expect(requestStateMessages(requests)).toEqual([
    ["idle", undefined],
    ["waiting", "prompt"],
    ["waiting", "approval"],
    ["waiting", "prompt"],
  ]);
});

test("Pi background label change sends no transient idle", async () => {
  const requests = await startRecordingServer("pi-background-label");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = piContext(() => true);
  await handlers.get("session_start")?.({ reason: "startup" }, context);
  eventHandlers.get("herdr:busy")?.({ active: true, label: "⏳ 1 subagent (worker)" }, context);
  await waitFor(() => requestStates(requests).at(-1) === "waiting");
  const stateCount = requestStates(requests).length;

  eventHandlers.get("herdr:busy")?.({ active: false }, context);
  eventHandlers.get("herdr:busy")?.({ active: true, label: "⏳ 2 subagents (worker, scout)" }, context);
  await Bun.sleep(50);

  expect(requestStates(requests)).toHaveLength(stateCount);
});

test("Pi reload reports background runs restored before its session start", async () => {
  const requests = await startRecordingServer("pi-background-reload");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const context = piContext(() => true);
  eventHandlers.get("herdr:busy")?.({ active: true, label: "⏳ 1 subagent (worker)" }, context);
  await handlers.get("session_start")?.({ reason: "reload" }, context);
  await waitFor(() => requestStates(requests).length >= 1);
  await Bun.sleep(25);

  expect(requestStateMessages(requests)).toEqual([["waiting", "awaiting background work"]]);
});

test("Pi reports the session replacement source", async () => {
  const requests = await startRecordingServer("pi-session-source");
  const { handlers, pi } = createExtensionHarness();

  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const sessionStart = handlers.get("session_start");
  expect(sessionStart).toBeDefined();
  await sessionStart?.(
    { reason: "new" },
    {
      hasUI: true,
      mode: "tui",
      isIdle: () => true,
      sessionManager: {
        getSessionFile: () => "/tmp/pi-new.jsonl",
        getSessionId: () => "pi-new",
      },
    },
  );

  const reportedSession = () =>
    requests.find((request) => isRecord(request) && request.method === "pane.report_agent_session");
  const deadline = Date.now() + 1_000;
  while (Date.now() < deadline && reportedSession() === undefined) {
    await Bun.sleep(5);
  }

  const request = reportedSession();
  expect(request).toBeDefined();
  expect(isRecord(request) && isRecord(request.params) ? request.params.session_start_source : null)
    .toBe("new");
});

test("Pi waits for a replacement session report before publishing state", async () => {
  const recordingSocketPath = join(tmpdir(), `trailboss-pi-session-order-${process.pid}.sock`);
  socketPath = recordingSocketPath;
  await rm(recordingSocketPath, { force: true });

  const requests: unknown[] = [];
  let acknowledgeSessionReport: (() => void) | undefined;
  const recordingServer = createServer((socket) => {
    let input = "";
    socket.setEncoding("utf8");
    socket.on("data", (chunk) => {
      input += chunk;
      const newline = input.indexOf("\n");
      if (newline === -1) {
        return;
      }
      const request = JSON.parse(input.slice(0, newline));
      requests.push(request);
      if (isRecord(request) && request.method === "pane.report_agent_session") {
        acknowledgeSessionReport = () => socket.end("{}\n");
        return;
      }
      socket.end("{}\n");
    });
  });
  server = recordingServer;
  await new Promise<void>((resolve, reject) => {
    recordingServer.once("error", reject);
    recordingServer.listen(originalPlatform === "win32" ? `\\\\.\\pipe\\${recordingSocketPath}` : recordingSocketPath, resolve);
  });

  configureIntegrationEnvironment(recordingSocketPath);
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const sessionStart = handlers.get("session_start");
  expect(sessionStart).toBeDefined();
  const sessionStartResult = sessionStart?.(
    { reason: "new" },
    {
      hasUI: true,
      mode: "tui",
      isIdle: () => false,
      sessionManager: {
        getSessionFile: () => "/tmp/pi-new.jsonl",
        getSessionId: () => "pi-new",
      },
    },
  );

  const deadline = Date.now() + 1_000;
  while (Date.now() < deadline && acknowledgeSessionReport === undefined) {
    await Bun.sleep(5);
  }
  expect(acknowledgeSessionReport).toBeDefined();
  expect(
    requests.some((request) => isRecord(request) && request.method === "pane.report_agent"),
  ).toBe(false);

  acknowledgeSessionReport?.();
  await sessionStartResult;

  const stateDeadline = Date.now() + 1_000;
  while (
    Date.now() < stateDeadline &&
    !requests.some((request) => isRecord(request) && request.method === "pane.report_agent")
  ) {
    await Bun.sleep(5);
  }
  expect(requests.map((request) => (isRecord(request) ? request.method : undefined))).toEqual([
    "pane.report_agent_session",
    "pane.report_agent",
  ]);
});

async function startDroppedFirstResponseServer(name: string) {
  const recordingSocketPath = join(tmpdir(), `trailboss-${name}-${process.pid}.sock`);
  socketPath = recordingSocketPath;
  await rm(recordingSocketPath, { force: true });

  let connectionCount = 0;
  const attemptedRequests: unknown[] = [];
  const deliveredRequests: unknown[] = [];
  const recordingServer = createServer((socket) => {
    connectionCount += 1;
    const connectionNumber = connectionCount;
    let input = "";
    socket.setEncoding("utf8");
    socket.on("data", (chunk) => {
      input += chunk;
      const newline = input.indexOf("\n");
      if (newline === -1) {
        return;
      }
      const request = JSON.parse(input.slice(0, newline));
      attemptedRequests.push(request);
      if (connectionNumber === 1) {
        return;
      }
      deliveredRequests.push(request);
      socket.end("{}\n");
    });
  });
  server = recordingServer;
  await new Promise<void>((resolve, reject) => {
    recordingServer.once("error", reject);
    recordingServer.listen(originalPlatform === "win32" ? `\\\\.\\pipe\\${recordingSocketPath}` : recordingSocketPath, resolve);
  });

  configureIntegrationEnvironment(recordingSocketPath);
  return {
    attemptedRequests,
    deliveredRequests,
    connectionCount: () => connectionCount,
  };
}

test("Oh My Pi retries working before a queued idle state", async () => {
  const { attemptedRequests } = await startDroppedFirstResponseServer("omp-retry");
  process.env.TRAILBOSS_OMP_IDLE_DEBOUNCE_MS = "0";
  const { handlers, pi } = createExtensionHarness();

  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(pi);

  const context = {
    hasUI: true,
    isIdle: () => false,
    sessionManager: {
      getSessionFile: () => undefined,
      getSessionId: () => undefined,
    },
  };
  handlers.get("session_start")?.({ reason: "startup" }, context);
  handlers.get("agent_end")?.({ messages: [] }, context);

  const deadline = Date.now() + 2_500;
  while (Date.now() < deadline && attemptedRequests.length < 3) {
    await Bun.sleep(5);
  }

  expect(attemptedRequests).toHaveLength(3);
  expect(attemptedRequests[1]).toEqual(attemptedRequests[0]);
  expect(requestState(attemptedRequests[0])).toBe("working");
  expect(requestState(attemptedRequests[2])).toBe("idle");
});

test("Oh My Pi keeps working when a turn ends with a scheduled continuation", async () => {
  const requests = await startRecordingServer("omp-will-continue");
  process.env.TRAILBOSS_OMP_IDLE_DEBOUNCE_MS = "0";
  const { handlers, pi } = createExtensionHarness();

  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(pi);

  let idle = true;
  const context = {
    hasUI: true,
    isIdle: () => idle,
    sessionManager: {
      getSessionFile: () => undefined,
      getSessionId: () => undefined,
    },
  };

  handlers.get("session_start")?.({ reason: "startup" }, context);
  await waitFor(() => requestStates(requests).length === 1);

  idle = false;
  handlers.get("agent_start")?.({}, context);
  await waitFor(() => requestStates(requests).length === 2);
  expect(requestStates(requests)).toEqual(["idle", "working"]);

  // OMP already scheduled an automatic continuation, so this loop end is not a
  // user-visible settle and must not publish idle. See issue #2851.
  handlers.get("agent_end")?.({ messages: [], willContinue: true }, context);
  await Bun.sleep(50);
  expect(requestStates(requests)).toEqual(["idle", "working"]);

  // The real terminal end still settles the pane.
  idle = true;
  handlers.get("agent_end")?.({ messages: [] }, context);
  await waitFor(() => requestStates(requests).length === 3);
  expect(requestStates(requests)).toEqual(["idle", "working", "idle"]);
});

test("Pi retries working state after an unanswered socket attempt", async () => {
  const { attemptedRequests, deliveredRequests, connectionCount } =
    await startDroppedFirstResponseServer("pi-retry");
  const { handlers, pi } = createExtensionHarness();

  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  install(pi);

  const sessionStart = handlers.get("session_start");
  expect(sessionStart).toBeDefined();
  await sessionStart?.(
    { reason: "startup" },
    {
      hasUI: true,
      mode: "tui",
      isIdle: () => false,
      sessionManager: {
        getSessionFile: () => undefined,
        getSessionId: () => undefined,
      },
    },
  );

  const reportedWorking = () =>
    deliveredRequests.some((request) => {
      if (!isRecord(request) || request.method !== "pane.report_agent") {
        return false;
      }
      const params = request.params;
      return isRecord(params) && params.state === "working";
    });

  const deadline = Date.now() + 2_500;
  while (Date.now() < deadline && !reportedWorking()) {
    await Bun.sleep(5);
  }

  expect(connectionCount()).toBeGreaterThanOrEqual(2);
  expect(attemptedRequests.length).toBeGreaterThanOrEqual(2);
  expect(attemptedRequests[1]).toEqual(attemptedRequests[0]);
  expect(reportedWorking()).toBe(true);
});

test("OMP overlapping ask and approval wait until both resolve before resuming", async () => {
  const requests = await startRecordingServer("omp-overlapping-waits");
  process.env.TRAILBOSS_OMP_IDLE_DEBOUNCE_MS = "0";
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(pi);
  const context = piContext(() => false);
  handlers.get("session_start")?.({}, context);
  await waitFor(() => requestStates(requests).length === 1);
  handlers.get("tool_approval_requested")?.({ reason: "Approve command" }, context);
  await waitFor(() => requestStates(requests).length === 2);
  handlers.get("tool_execution_start")?.({ toolName: "ask", args: { questions: [{ question: "Choose target" }] } }, context);
  handlers.get("tool_approval_resolved")?.({}, context);
  await Bun.sleep(25);
  // Both wait for the user's answer, so the second adds no new report.
  expect(requestStates(requests)).toEqual(["working", "waiting"]);
  handlers.get("tool_execution_end")?.({ toolName: "ask" }, context);
  await waitFor(() => requestStates(requests).length === 3);
  expect(requestStates(requests).at(-1)).toBe("working");
  handlers.get("agent_end")?.({ messages: [] }, context);
  await waitFor(() => requestStates(requests).length === 4);
  expect(requestStates(requests).at(-1)).toBe("idle");
});

test("OMP reports a question at the end of a turn and when asking, until the user answers", async () => {
  const requests = await startRecordingServer("omp-question");
  process.env.TRAILBOSS_OMP_IDLE_DEBOUNCE_MS = "0";
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(pi);
  const context = piContext(() => false);
  const reports = () =>
    requests
      .filter((request) => isRecord(request) && request.method === "pane.report_agent")
      .map((request) => [requestState(request), (request as { params: { message?: string } }).params.message]);
  const reply = (text: string) => ({ messages: [{ role: "assistant", content: [{ type: "text", text }] }] });
  handlers.get("session_start")?.({}, context);
  await waitFor(() => reports().length === 1);

  handlers.get("agent_end")?.(reply("Staged.\n\nShould I install it?"), context);
  await waitFor(() => reports().length === 2);
  expect(reports().at(-1)).toEqual(["waiting", "question"]);
  handlers.get("input")?.({ text: "yes" }, { ...context, hasUI: true });
  await waitFor(() => reports().length === 3);
  expect(reports().at(-1)).toEqual(["idle", undefined]);

  handlers.get("agent_start")?.({}, context);
  handlers.get("tool_execution_start")?.({ toolName: "ask", args: {} }, context);
  await waitFor(() => reports().length === 5);
  expect(reports().at(-1)).toEqual(["waiting", "question"]);
  handlers.get("tool_execution_end")?.({ toolName: "ask" }, context);
  handlers.get("agent_end")?.(reply("Installed."), context);
  await waitFor(() => reports().at(-1)?.[0] === "idle");
  expect(reports().at(-1)).toEqual(["idle", undefined]);
});

test("OMP keeps a reply request pending when background work wakes the agent, until the user answers", async () => {
  const requests = await startRecordingServer("omp-reply-request-wake");
  process.env.TRAILBOSS_OMP_IDLE_DEBOUNCE_MS = "0";
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(pi);
  const context = piContext(() => false);
  const reports = () =>
    requests
      .filter((request) => isRecord(request) && request.method === "pane.report_agent")
      .map((request) => [requestState(request), (request as { params: { message?: string } }).params.message]);
  const waitForReport = (expected: unknown[]) =>
    waitFor(() => JSON.stringify(reports().at(-1)) === JSON.stringify(expected));
  const reply = (text: string, extra: Record<string, unknown> = {}) =>
    ({ ...extra, messages: [{ role: "assistant", content: [{ type: "text", text }] }] });
  handlers.get("session_start")?.({}, context);
  await waitForReport(["working", undefined]);

  // The visible reply asks for an answer while a background worker runs.
  handlers.get("agent_end")?.(reply("Drafts ready.\n\n**Next:** reply with three answers: \"post\" or \"edit\" for the Carl reply, then one letter for each decision. Example: \"post, A, A\".\n\nMon Nov 30 2026, CST", { willContinue: true, awaitingAsyncWork: true }), context);
  await waitForReport(["waiting", "question"]);

  // The worker finishes and wakes the agent; the user has not answered.
  handlers.get("input")?.({ text: "worker done", source: "extension" }, context);
  handlers.get("agent_start")?.({}, context);
  await waitForReport(["working", undefined]);
  handlers.get("agent_end")?.(reply("The worker finished. Its results are in the report."), context);
  await waitForReport(["waiting", "question"]);

  handlers.get("input")?.({ text: "post, A, A", source: "interactive" }, context);
  await waitForReport(["idle", undefined]);
  handlers.get("agent_start")?.({}, context);
  await waitForReport(["working", undefined]);
  handlers.get("agent_end")?.(reply("Posted."), context);
  await waitForReport(["idle", undefined]);
});

test("OMP clears a reply request when the user answers through chat submit", async () => {
  const requests = await startRecordingServer("omp-reply-request-chat-answer");
  process.env.TRAILBOSS_OMP_IDLE_DEBOUNCE_MS = "0";
  const harness = createExtensionHarness();
  const { handlers } = harness;
  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  const sent: unknown[] = [];
  // OMP's pi.sendUserMessage prompts directly and emits no input event.
  install({ ...harness.pi, sendUserMessage: (content: unknown) => { sent.push(content); } });
  const context = {
    hasUI: true,
    isIdle: () => true,
    hasPendingMessages: () => false,
    sessionManager: {
      getSessionFile: () => restartRequest.session_path,
      getSessionId: () => "exact-conversation",
    },
  };
  const reports = () =>
    requests
      .filter((request) => isRecord(request) && request.method === "pane.report_agent")
      .map((request) => [requestState(request), (request as { params: { message?: string } }).params.message]);
  const waitForReport = (expected: unknown[]) =>
    waitFor(() => JSON.stringify(reports().at(-1)) === JSON.stringify(expected));
  const reply = (text: string) => ({ messages: [{ role: "assistant", content: [{ type: "text", text }] }] });
  const ready = Promise.withResolvers<void>();
  net.createServer = (...args) => {
    const endpointServer = Reflect.apply(createServer, net, args);
    endpointServer.once("listening", ready.resolve);
    endpointServer.once("error", ready.reject);
    return endpointServer;
  };
  try {
    handlers.get("session_start")?.({}, context);
  } finally {
    net.createServer = createServer;
  }
  await ready.promise;
  await waitForReport(["idle", undefined]);

  handlers.get("agent_start")?.({}, context);
  await waitForReport(["working", undefined]);
  handlers.get("agent_end")?.(reply("Drafts ready.\n\nReply with A or B."), context);
  await waitForReport(["waiting", "question"]);

  const { pid, pane_id, session_path } = restartRequest;
  const frame = { operation: "chat_submit", pid, pane_id, session_path, text: "A", idempotency_key: "answer-1" };
  expect(await controlRequest(`${JSON.stringify(frame)}\n`)).toMatchObject({ status: "accepted" });
  expect(sent).toEqual(["A"]);
  await waitForReport(["idle", undefined]);

  handlers.get("agent_start")?.({}, context);
  await waitForReport(["working", undefined]);
  handlers.get("agent_end")?.(reply("Posted A."), context);
  await waitForReport(["idle", undefined]);
});

test("OMP reads an aborted turn like Pi: no new request from its text, and the user's abort clears", async () => {
  const requests = await startRecordingServer("omp-reply-request-abort");
  process.env.TRAILBOSS_OMP_IDLE_DEBOUNCE_MS = "0";
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(pi);
  const context = piContext(() => false);
  const reports = () =>
    requests
      .filter((request) => isRecord(request) && request.method === "pane.report_agent")
      .map((request) => [requestState(request), (request as { params: { message?: string } }).params.message]);
  const waitForReport = (expected: unknown[]) =>
    waitFor(() => JSON.stringify(reports().at(-1)) === JSON.stringify(expected));
  const reply = (text: string, stopReason = "stop") =>
    ({ messages: [{ role: "assistant", stopReason, content: [{ type: "text", text }] }] });
  handlers.get("session_start")?.({}, context);
  await waitForReport(["working", undefined]);

  // An aborted turn's partial text does not raise a new request.
  handlers.get("agent_end")?.(reply("Drafts ready.\n\nPick one: A", "aborted"), context);
  await waitForReport(["idle", undefined]);

  // A request survives an aborted turn the user did not start.
  handlers.get("agent_start")?.({}, context);
  handlers.get("agent_end")?.(reply("Drafts ready.\n\nPick one: A or B."), context);
  await waitForReport(["waiting", "question"]);
  handlers.get("agent_start")?.({}, context);
  await waitForReport(["working", undefined]);
  handlers.get("agent_end")?.(reply("", "aborted"), context);
  await waitForReport(["waiting", "question"]);

  // The user's own input and an aborted turn after it leave nothing pending.
  handlers.get("input")?.({ text: "stop", source: "interactive" }, context);
  handlers.get("agent_start")?.({}, context);
  await waitForReport(["working", undefined]);
  handlers.get("agent_end")?.(reply("Pick one: A", "aborted"), context);
  await waitForReport(["idle", undefined]);
});

test("OMP resolving an idle approval returns to idle without hiding an explicit blocker", async () => {
  const requests = await startRecordingServer("omp-idle-wait");
  const { eventHandlers, handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(pi);
  const context = piContext(() => true);
  handlers.get("session_start")?.({}, context);
  await waitFor(() => requestStates(requests).length === 1);
  handlers.get("tool_approval_requested")?.({ reason: "Approve command" }, context);
  await waitFor(() => requestStates(requests).length === 2);
  eventHandlers.get("herdr:blocked")?.({ active: true, label: "Missing dependency" }, context);
  await waitFor(() => requestStates(requests).length === 3);
  handlers.get("tool_approval_resolved")?.({}, context);
  await Bun.sleep(25);
  expect(requestStates(requests)).toEqual(["idle", "waiting", "blocked"]);
  eventHandlers.get("herdr:blocked")?.({ active: false }, context);
  await waitFor(() => requestStates(requests).length === 4);
  expect(requestStates(requests).at(-1)).toBe("idle");
});

test("OMP retry holds working before publishing failure blocked and recovers on restart", async () => {
  const requests = await startRecordingServer("omp-failure-blocked");
  process.env.TRAILBOSS_OMP_RETRY_GRACE_MS = "50";
  const { handlers, pi } = createExtensionHarness();
  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(pi);
  const context = piContext(() => false);
  handlers.get("session_start")?.({}, context);
  await waitFor(() => requestStates(requests).length === 1);
  handlers.get("agent_end")?.({ messages: [{ role: "assistant", stopReason: "error", errorMessage: "503 service unavailable" }] }, context);
  expect(requestStates(requests)).toEqual(["working"]);
  await waitFor(() => requestStates(requests).length === 2);
  expect(requestStates(requests)).toEqual(["working", "blocked"]);
  handlers.get("agent_start")?.({}, context);
  await waitFor(() => requestStates(requests).length === 3);
  expect(requestStates(requests).at(-1)).toBe("working");
});

for (const socketPlugin of socketPlugins) {
  test(socketPlugin.name + " distinguishes human waiting from failure blockers", async () => {
    const requests = await startRecordingServer(socketPlugin.name.toLowerCase() + "-waiting");
    process.argv = ["bun", "/$bunfs/root/src/index.js", "run"];
    const { TrailbossAgentStatePlugin } = await importFresh(socketPlugin.modulePath);
    const plugin = await TrailbossAgentStatePlugin();
    for (const type of ["permission.asked", "permission.replied", "question.asked", "question.rejected", "session.error", "session.idle"]) {
      await plugin.event({ event: { type, properties: { sessionID: socketPlugin.sessionID } } });
    }
    expect(requestStates(requests)).toEqual(["waiting", "working", "waiting", "working", "blocked", "idle"]);
  });
}

function completionHandlers(handlers: Map<string, Handler>): string[] {
  return ["agent_end", "agent_settled"].filter((event) => handlers.has(event));
}

function piContext(isIdle: () => boolean) {
  return {
    hasUI: true,
    mode: "tui",
    isIdle,
    sessionManager: {
      getSessionFile: () => undefined,
      getSessionId: () => undefined,
    },
  };
}

function requestStates(requests: unknown[]): unknown[] {
  return requests
    .filter((request) => isRecord(request) && request.method === "pane.report_agent")
    .map(requestState);
}

async function waitFor(predicate: () => boolean, timeoutMs = 1_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline && !predicate()) {
    await Bun.sleep(5);
  }
  expect(predicate()).toBe(true);
}

function requestState(request: unknown): unknown {
  if (!isRecord(request) || !isRecord(request.params)) {
    return undefined;
  }
  return request.params.state;
}

function requestStateMessages(requests: unknown[]): unknown[][] {
  return requests
    .filter((request) => isRecord(request) && request.method === "pane.report_agent")
    .map((request) => {
      const params = isRecord(request) && isRecord(request.params) ? request.params : {};
      return [params.state, params.message];
    });
}

function requestSessionPath(request: unknown): unknown {
  if (!isRecord(request) || !isRecord(request.params)) {
    return undefined;
  }
  return request.params.agent_session_path;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

const ompControlDirectory = `/tmp/trailboss-omp-control-${process.geteuid?.()}`;
const ompControlEndpoint = `${ompControlDirectory}/${process.pid}.sock`;
const restartRequest = {
  operation: "restart-if-idle",
  pid: process.pid,
  pane_id: "test:p1",
  session_path: "/custom/sessions/exact-conversation.jsonl",
};

type RestartTestState = {
  idle: boolean;
  pending: boolean;
  editor: string;
  sessionPath: string;
  jobs: {
    running: unknown[];
    recent: unknown[];
    delivery: { queued: number; delivering: boolean };
  } | null;
  shutdowns: number;
};

async function startRestartHarness() {
  await startRecordingServer("omp-restart-control");
  const harness = createExtensionHarness();
  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(harness.pi);
  const state: RestartTestState = {
    idle: true,
    pending: false,
    editor: "",
    sessionPath: restartRequest.session_path,
    jobs: { running: [], recent: [], delivery: { queued: 0, delivering: false } },
    shutdowns: 0,
  };
  const context = {
    hasUI: true,
    isIdle: () => state.idle,
    hasPendingMessages: () => state.pending,
    ui: { getEditorText: () => state.editor },
    getAsyncJobSnapshot: () => state.jobs,
    sessionManager: {
      getSessionFile: () => state.sessionPath,
      getSessionId: () => "exact-conversation",
    },
    shutdown: () => { state.shutdowns += 1; },
  };
  const ready = Promise.withResolvers<void>();
  net.createServer = (...args) => {
    const endpointServer = Reflect.apply(createServer, net, args);
    endpointServer.once("listening", ready.resolve);
    endpointServer.once("error", ready.reject);
    return endpointServer;
  };
  try {
    harness.handlers.get("session_start")?.({}, context);
  } finally {
    net.createServer = createServer;
  }
  await ready.promise;
  return { ...harness, state, context };
}

function controlRequest(frame = `${JSON.stringify(restartRequest)}\n`): Promise<unknown> {
  const { promise, resolve, reject } = Promise.withResolvers<unknown>();
  const client = net.createConnection(ompControlEndpoint);
  let response = "";
  client.setEncoding("utf8");
  client.setTimeout(1500, () => client.destroy(new Error("control-response-timeout")));
  client.on("error", reject);
  client.on("connect", () => client.write(frame));
  client.on("data", (chunk) => { response += chunk; });
  client.on("end", () => {
    try {
      resolve(JSON.parse(response));
    } catch (error) {
      reject(error);
    }
  });
  return promise;
}

test("OMP restart endpoint is private and admits only one graceful shutdown request", async () => {
  const { state } = await startRestartHarness();
  expect(lstatSync(ompControlDirectory).mode & 0o777).toBe(0o700);
  expect(lstatSync(ompControlEndpoint).mode & 0o777).toBe(0o600);
  expect(await controlRequest()).toEqual({ status: "accepted", reason: "shutdown-requested" });
  expect(await controlRequest()).toEqual({ status: "skipped", reason: "restart-already-accepted" });
  expect(state.shutdowns).toBe(1);
});

const restartGuards: Array<{
  name: string;
  change: (state: RestartTestState) => void;
  reason: string;
}> = [
  { name: "active runtime", change: (state) => { state.idle = false; }, reason: "runtime-not-idle" },
  { name: "pending messages", change: (state) => { state.pending = true; }, reason: "pending-messages" },
  { name: "draft including whitespace", change: (state) => { state.editor = " "; }, reason: "editor-not-empty" },
  { name: "running async job", change: (state) => { state.jobs!.running.push({ id: "worker" }); }, reason: "async-jobs-running" },
  { name: "queued async delivery", change: (state) => { state.jobs!.delivery.queued = 1; }, reason: "async-delivery-pending" },
  { name: "in-flight async delivery", change: (state) => { state.jobs!.delivery.delivering = true; }, reason: "async-delivery-pending" },
  { name: "session changed without report event", change: (state) => { state.sessionPath = "/custom/other.jsonl"; }, reason: "session-mismatch" },
];

for (const guard of restartGuards) {
  test(`OMP restart skips ${guard.name} using live context`, async () => {
    const { state } = await startRestartHarness();
    guard.change(state);
    expect(await controlRequest()).toEqual({ status: "skipped", reason: guard.reason });
    expect(state.shutdowns).toBe(0);
  });
}

for (const capability of ["isIdle", "hasPendingMessages", "getAsyncJobSnapshot", "shutdown"]) {
  test(`OMP restart fails closed without public ${capability}`, async () => {
    const { context, state } = await startRestartHarness();
    Reflect.deleteProperty(context, capability);
    expect(await controlRequest()).toEqual({ status: "skipped", reason: "runtime-capability-unavailable" });
    expect(state.shutdowns).toBe(0);
  });
}

test("OMP restart fails closed without editor or with unreadable async state", async () => {
  const { context, state } = await startRestartHarness();
  Reflect.deleteProperty(context.ui, "getEditorText");
  expect(await controlRequest()).toEqual({ status: "skipped", reason: "runtime-capability-unavailable" });
  context.ui.getEditorText = () => "";
  context.getAsyncJobSnapshot = () => { throw new Error("unavailable"); };
  expect(await controlRequest()).toEqual({ status: "skipped", reason: "runtime-state-unavailable" });
  expect(state.shutdowns).toBe(0);
});

for (const snapshot of ["null", "historical"]) {
  test(`OMP restart permits ${snapshot} async snapshot with no active work`, async () => {
    const { state } = await startRestartHarness();
    if (snapshot === "null") state.jobs = null;
    else state.jobs!.recent.push({ id: "completed-worker" });
    expect(await controlRequest()).toEqual({ status: "accepted", reason: "shutdown-requested" });
    expect(state.shutdowns).toBe(1);
  });
}

test("OMP restart fails closed for malformed async snapshot", async () => {
  const { context, state } = await startRestartHarness();
  Reflect.set(context, "getAsyncJobSnapshot", () => undefined);
  expect(await controlRequest()).toEqual({ status: "skipped", reason: "async-state-unavailable" });
  expect(state.shutdowns).toBe(0);
});

test("OMP restart rejects malformed and foreign requests without shutdown", async () => {
  const { state } = await startRestartHarness();
  const cases = [
    ["not-json\n", "invalid-request"],
    [`${JSON.stringify(restartRequest)}\n{}\n`, "invalid-frame"],
    [`${JSON.stringify({ ...restartRequest, pid: process.pid + 1 })}\n`, "pid-mismatch"],
    [`${JSON.stringify({ ...restartRequest, pane_id: "foreign" })}\n`, "pane-mismatch"],
    [`${JSON.stringify({ ...restartRequest, session_path: "/stale.jsonl" })}\n`, "session-mismatch"],
    [`${JSON.stringify({ ...restartRequest, session_path: "relative.jsonl" })}\n`, "invalid-request"],
  ];
  for (const [frame, reason] of cases) {
    expect(await controlRequest(frame)).toEqual({ status: "skipped", reason });
  }
  expect(state.shutdowns).toBe(0);
});

test("OMP restart preserves waiting, explicit blockers, active and retry guards", async () => {
  const { state, handlers, eventHandlers, context } = await startRestartHarness();
  handlers.get("tool_approval_requested")?.({}, context);
  expect(await controlRequest()).toEqual({ status: "skipped", reason: "reporter-not-idle" });
  handlers.get("tool_approval_resolved")?.({}, context);
  eventHandlers.get("herdr:blocked")?.({ active: true }, context);
  expect(await controlRequest()).toEqual({ status: "skipped", reason: "reporter-not-idle" });
  eventHandlers.get("herdr:blocked")?.({ active: false }, context);
  handlers.get("agent_start")?.({}, context);
  expect(await controlRequest()).toEqual({ status: "skipped", reason: "reporter-not-idle" });
  handlers.get("agent_end")?.({ messages: [{ role: "assistant", stopReason: "error", errorMessage: "503 unavailable" }] }, context);
  expect(await controlRequest()).toEqual({ status: "skipped", reason: "reporter-not-idle" });
  expect(state.shutdowns).toBe(0);
});

test("OMP restart captures switched context and flushes acceptance across synchronous shutdown", async () => {
  const { handlers, context, state } = await startRestartHarness();
  const switched = {
    ...context,
    ui: { getEditorText: () => "new draft" },
    shutdown: () => {
      state.shutdowns += 1;
      handlers.get("session_shutdown")?.({}, undefined);
    },
  };
  handlers.get("session_switch")?.({ reason: "resume" }, switched);
  expect(await controlRequest()).toEqual({ status: "skipped", reason: "editor-not-empty" });
  switched.ui.getEditorText = () => "";
  expect(await controlRequest()).toEqual({ status: "accepted", reason: "shutdown-requested" });
  expect(state.shutdowns).toBe(1);
  expect(existsSync(ompControlEndpoint)).toBe(false);
});

test("OMP shutdown closes unfinished control clients and removes its endpoint", async () => {
  const { handlers } = await startRestartHarness();
  const client = net.createConnection(ompControlEndpoint);
  const connected = Promise.withResolvers<void>();
  client.once("connect", connected.resolve);
  client.once("error", connected.reject);
  await connected.promise;
  client.write('{"operation":');
  const closed = Promise.withResolvers<void>();
  client.once("close", closed.resolve);
  handlers.get("session_shutdown")?.({}, undefined);
  await closed.promise;
  expect(existsSync(ompControlEndpoint)).toBe(false);
});

test("OMP extension reload never replaces or removes another live endpoint", async () => {
  const { context } = await startRestartHarness();
  const second = createExtensionHarness();
  const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
  install(second.pi);
  const before = lstatSync(ompControlEndpoint);
  second.handlers.get("session_start")?.({}, context);
  second.handlers.get("session_shutdown")?.({}, undefined);
  expect(lstatSync(ompControlEndpoint).ino).toBe(before.ino);
  expect(await controlRequest()).toEqual({ status: "accepted", reason: "shutdown-requested" });
});

test("OMP reporter refuses a symlink endpoint without following or unlinking it", async () => {
  const { handlers, context } = await startRestartHarness();
  handlers.get("session_shutdown")?.({}, undefined);
  symlinkSync(`/tmp/trailboss-absent-target-${process.pid}`, ompControlEndpoint);
  try {
    const replacement = createExtensionHarness();
    const { default: install } = await importFresh("./omp/trailboss-agent-state.ts");
    install(replacement.pi);
    replacement.handlers.get("session_start")?.({}, context);
    replacement.handlers.get("session_shutdown")?.({}, undefined);
    expect(lstatSync(ompControlEndpoint).isSymbolicLink()).toBe(true);
  } finally {
    unlinkSync(ompControlEndpoint);
  }
});

const piControlEndpoint = `/tmp/trailboss-pi-control-${process.geteuid?.()}/${process.pid}.sock`;
const piRequest = {
  pid: process.pid,
  pane_id: "test:p1",
  session_path: "/tmp/pri/sessions/a.jsonl",
};

type PiRestartTestState = {
  idle: boolean;
  pending: boolean;
  editor: string;
  sessionPath: string;
  shutdowns: number;
  // pi-subagents: whether its `subagent` tool is loaded and how its status RPC answers.
  subagentTool: boolean;
  subagentStatus: "fleet" | "silent" | "no-fleet";
  totalActive: number;
  statusRequests: number;
  beforeStatusReply?: () => void;
};

// A Pi extension API whose event bus answers pi-subagents status RPCs from `state`.
function piRestartApi(harness: ReturnType<typeof createExtensionHarness>, state: PiRestartTestState) {
  const listeners = new Map<string, Set<Handler>>();
  return {
    on: harness.pi.on,
    getAllTools: () => [{ name: "read" }, ...(state.subagentTool ? [{ name: "subagent" }] : [])],
    events: {
      on(event: string, handler: Handler) {
        harness.eventHandlers.set(event, handler);
        const handlers = listeners.get(event) ?? new Set<Handler>();
        handlers.add(handler);
        listeners.set(event, handlers);
        return () => handlers.delete(handler);
      },
      emit(event: string, data: { requestId?: string; method?: string }) {
        if (event !== "subagents:rpc:v1:request" || data?.method !== "status") return;
        state.statusRequests += 1;
        if (state.subagentStatus === "silent") return;
        const fleet = { version: 1, entries: [], totalActive: state.totalActive, omitted: 0 };
        const reply = {
          version: 1,
          requestId: data.requestId,
          success: true,
          data: state.subagentStatus === "fleet" ? { text: "", fleet } : { text: "" },
        };
        queueMicrotask(() => {
          state.beforeStatusReply?.();
          for (const handler of listeners.get(`subagents:rpc:v1:reply:${data.requestId}`) ?? []) {
            handler(reply, undefined);
          }
        });
      },
    },
  };
}

async function startPiRestartHarness() {
  const requests = await startRecordingServer("pi-restart-control");
  const harness = createExtensionHarness();
  const { default: install } = await importFresh("./pi/trailboss-agent-state.ts");
  const state: PiRestartTestState = {
    idle: true,
    pending: false,
    editor: "",
    sessionPath: piRequest.session_path,
    shutdowns: 0,
    subagentTool: true,
    subagentStatus: "fleet",
    totalActive: 0,
    statusRequests: 0,
  };
  install(piRestartApi(harness, state));
  const context = {
    hasUI: true,
    mode: "tui",
    isIdle: () => state.idle,
    hasPendingMessages: () => state.pending,
    ui: { getEditorText: () => state.editor },
    sessionManager: {
      getSessionFile: () => state.sessionPath,
      getSessionId: () => "a",
    },
    shutdown: () => { state.shutdowns += 1; },
  };
  const ready = Promise.withResolvers<void>();
  net.createServer = (...args) => {
    const endpointServer = Reflect.apply(createServer, net, args);
    endpointServer.once("listening", ready.resolve);
    endpointServer.once("error", ready.reject);
    return endpointServer;
  };
  try {
    await harness.handlers.get("session_start")?.({ reason: "startup" }, context);
  } finally {
    net.createServer = createServer;
  }
  await ready.promise;
  return { ...harness, state, context, requests };
}

function piControlRequest(request: Record<string, unknown>): Promise<unknown> {
  const { promise, resolve, reject } = Promise.withResolvers<unknown>();
  const client = net.createConnection(piControlEndpoint);
  let response = "";
  client.setEncoding("utf8");
  client.setTimeout(3000, () => client.destroy(new Error("control-response-timeout")));
  client.on("error", reject);
  client.on("connect", () => client.write(`${JSON.stringify(request)}\n`));
  client.on("data", (chunk) => { response += chunk; });
  client.on("end", () => {
    try {
      resolve(JSON.parse(response));
    } catch (error) {
      reject(error);
    }
  });
  return promise;
}

// A coordinator relays Tommy's answer: Core clears only the reply request.
test("Pi reply-answered control clears a reply request but refuses a dialog wait", async () => {
  const { handlers, state, context, requests } = await startPiRestartHarness();
  let reply = "";
  context.sessionManager.getBranch = () =>
    [{ type: "message", message: { role: "assistant", content: [{ type: "text", text: reply }] } }];
  const reports = () => requests
    .filter((request) => isRecord(request) && request.method === "pane.report_agent")
    .map((request) => [requestState(request), (request as { params: { message?: string } }).params.message]);
  const waitForReport = (expected: unknown[]) =>
    waitFor(() => JSON.stringify(reports().at(-1)) === JSON.stringify(expected));
  const turn = async (text: string) => {
    state.idle = false;
    handlers.get("agent_start")?.({}, context);
    await waitForReport(["working", undefined]);
    reply = text;
    state.idle = true;
    handlers.get("agent_settled")?.({}, context);
  };
  const answered = () => piControlRequest({ ...piRequest, operation: "reply-answered" });

  await turn("Pick one: A or B.");
  await waitForReport(["waiting", "question"]);
  expect(await answered()).toEqual({ status: "accepted", reason: "cleared" });
  await waitForReport(["idle", undefined]);
  expect(await answered()).toEqual({ status: "accepted", reason: "" });

  // The cleared request is not carried into the next turn a worker starts.
  await turn("Pick one: A or B.");
  await waitForReport(["waiting", "question"]);
  state.idle = false;
  handlers.get("agent_start")?.({}, context);
  await waitForReport(["working", undefined]);
  expect(await answered()).toEqual({ status: "accepted", reason: "cleared" });
  reply = "The worker finished.";
  state.idle = true;
  handlers.get("agent_settled")?.({}, context);
  await waitForReport(["idle", undefined]);

  // A dialog stays with Tommy, and so does the reply request behind it.
  await turn("Pick one: A or B.");
  await waitForReport(["waiting", "question"]);
  handlers.get("ui_prompt_start")?.({ kind: "confirm" }, context);
  await waitForReport(["waiting", "prompt"]);
  expect(await answered()).toEqual({ status: "skipped", reason: "dialog-wait" });
  expect(reports().at(-1)).toEqual(["waiting", "prompt"]);
  handlers.get("ui_prompt_end")?.({ kind: "confirm" }, context);
  await waitForReport(["waiting", "question"]);
});

// PRI-01 Idle Pi restarts into its exact session in the same shell.
test("Pi v11 reporter returns its own launch and restarts an idle session once", async () => {
  const { state } = await startPiRestartHarness();
  expect(lstatSync(piControlEndpoint).mode & 0o777).toBe(0o600);
  expect(await piControlRequest({ ...piRequest, operation: "launch-info" })).toEqual({
    status: "accepted",
    reason: "",
    result: { argv: process.argv, exec_path: process.execPath },
  });
  expect(state.shutdowns).toBe(0);
  expect(await piControlRequest({ ...piRequest, operation: "restart-if-idle" })).toEqual({
    status: "accepted",
    reason: "shutdown-requested",
  });
  expect(state.statusRequests).toBe(1);
  expect(await piControlRequest({ ...piRequest, operation: "restart-if-idle" })).toEqual({
    status: "skipped",
    reason: "restart-already-accepted",
  });
  expect(state.shutdowns).toBe(1);
});

// PRI-04 Pi with background work is skipped.
const piBackgroundConditions: Array<{
  condition: string;
  change: (state: PiRestartTestState, eventHandlers: Map<string, Handler>) => void;
  reason: string;
  publishes?: string;
}> = [
  {
    condition: "pi-subagents has raised herdr:busy for one running async run",
    change: (_state, eventHandlers) => { eventHandlers.get("herdr:busy")?.({ active: true }, undefined); },
    // Core sees the published waiting state and skips as not_idle first.
    reason: "reporter-not-idle",
    publishes: "waiting",
  },
  {
    condition: "pi-subagents status reports fleet.totalActive 1 while herdr:busy is clear",
    change: (state) => { state.totalActive = 1; },
    reason: "async-jobs-running",
  },
  {
    condition: "pi-subagents status does not reply within the deadline",
    change: (state) => { state.subagentStatus = "silent"; },
    reason: "async-state-unavailable",
  },
  {
    condition: "pi-subagents status replies without a fleet field",
    change: (state) => { state.subagentStatus = "no-fleet"; },
    reason: "async-state-unavailable",
  },
];

for (const row of piBackgroundConditions) {
  test(`Pi restart is skipped when ${row.condition}`, async () => {
    const { state, eventHandlers, requests } = await startPiRestartHarness();
    row.change(state, eventHandlers);
    if (row.publishes) {
      await waitFor(() => requestStates(requests).at(-1) === row.publishes);
    }
    expect(await piControlRequest({ ...piRequest, operation: "restart-if-idle" })).toEqual({
      status: "skipped",
      reason: row.reason,
    });
    expect(state.shutdowns).toBe(0);
  });
}

test("Pi restart rechecks every synchronous gate after the background-run query", async () => {
  const { state } = await startPiRestartHarness();
  state.beforeStatusReply = () => { state.editor = "typed while waiting"; };
  expect(await piControlRequest({ ...piRequest, operation: "restart-if-idle" })).toEqual({
    status: "skipped",
    reason: "editor-not-empty",
  });
  expect(state.statusRequests).toBe(1);
  expect(state.shutdowns).toBe(0);
});

// PRI-05 Pi without pi-subagents restarts without a background-work query.
test("Pi restart without a subagent tool accepts without a pi-subagents status query", async () => {
  const { state } = await startPiRestartHarness();
  state.subagentTool = false;
  expect(await piControlRequest({ ...piRequest, operation: "restart-if-idle" })).toEqual({
    status: "accepted",
    reason: "shutdown-requested",
  });
  expect(state.statusRequests).toBe(0);
  expect(state.shutdowns).toBe(1);
});

// PRI-06 Busy, drafted, blocked or focused Pi agents are skipped (reporter rows;
// Working, Blocked and focused are Core rows in restart_idle.rs).
const piDraftedStates: Array<{ state: string; change: (state: PiRestartTestState) => void; reason: string }> = [
  { state: "the Pi agent is Idle with the queued follow-up \"next\"", change: (state) => { state.pending = true; }, reason: "pending-messages" },
  { state: "the Pi agent is Idle with \"draft\" in its editor", change: (state) => { state.editor = "draft"; }, reason: "editor-not-empty" },
];

for (const row of piDraftedStates) {
  test(`Pi restart is skipped when ${row.state}`, async () => {
    const { state } = await startPiRestartHarness();
    row.change(state);
    expect(await piControlRequest({ ...piRequest, operation: "restart-if-idle" })).toEqual({
      status: "skipped",
      reason: row.reason,
    });
    expect(state.shutdowns).toBe(0);
  });
}
