import * as fs from "node:fs";
import * as path from "node:path";
import * as vscode from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  TransportKind,
} from "vscode-languageclient/node";

let client: LanguageClient | undefined;

function resolveManifestPath(): string | undefined {
  const cfg = vscode.workspace.getConfiguration("kento");
  const configured = cfg.get<string>("manifestPath", "").trim();
  const root = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;

  if (configured) {
    return path.isAbsolute(configured)
      ? configured
      : root
        ? path.join(root, configured)
        : configured;
  }

  if (root) {
    const candidate = path.join(root, "kento.toml");
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }

  return undefined;
}

async function startClient(context: vscode.ExtensionContext): Promise<void> {
  const cfg = vscode.workspace.getConfiguration("kento");
  const binary = cfg.get<string>("binaryPath", "kento").trim() || "kento";
  const manifest = resolveManifestPath();

  const args = ["lsp"];
  if (manifest) {
    args.push("--manifest", manifest);
  }

  const serverOptions: ServerOptions = {
    command: binary,
    args,
    transport: TransportKind.stdio,
  };

  const clientOptions: LanguageClientOptions = {
    documentSelector: [
      { scheme: "file", language: "json", pattern: "**/*.tokens.json" },
      { scheme: "file", language: "json", pattern: "**/*.resolver.json" },
      { scheme: "file", pattern: "**/kento.toml" },
    ],
    synchronize: {
      fileEvents: [
        vscode.workspace.createFileSystemWatcher("**/*.tokens.json"),
        vscode.workspace.createFileSystemWatcher("**/*.resolver.json"),
        vscode.workspace.createFileSystemWatcher("**/kento.toml"),
      ],
    },
  };

  client = new LanguageClient(
    "kento",
    "Kento Design Token Language Server",
    serverOptions,
    clientOptions,
  );

  try {
    await client.start();
    context.subscriptions.push(client);
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    void vscode.window.showErrorMessage(
      `Failed to start Kento LSP ('${binary} lsp'): ${msg}. Ensure 'kento' is installed or configure 'kento.binaryPath'.`,
    );
  }
}

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  await startClient(context);

  context.subscriptions.push(
    vscode.commands.registerCommand("kento.restartLsp", async () => {
      if (client) {
        await client.stop();
        client = undefined;
      }
      await startClient(context);
      void vscode.window.showInformationMessage("Kento Language Server restarted.");
    }),
  );

  context.subscriptions.push(
    vscode.commands.registerCommand("kento.runTests", () => {
      const cfg = vscode.workspace.getConfiguration("kento");
      const binary = cfg.get<string>("binaryPath", "kento").trim() || "kento";
      const manifest = resolveManifestPath();
      const term = vscode.window.createTerminal("Kento Test");
      term.show(true);
      const cmd = manifest
        ? `${binary} test --manifest "${manifest}"`
        : `${binary} test`;
      term.sendText(cmd);
    }),
  );
}

export async function deactivate(): Promise<void> {
  if (client) {
    await client.stop();
    client = undefined;
  }
}
