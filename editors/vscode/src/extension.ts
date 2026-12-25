import * as vscode from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  TransportKind,
} from "vscode-languageclient/node";

let client: LanguageClient | undefined;

const hidl = () =>
  vscode.workspace.getConfiguration("hidl").get<string>("serverPath", "hidl");

/** `hidl debug` finds out itself whether it gets a script, a project or a game. */
class Debugger
  implements vscode.DebugAdapterDescriptorFactory, vscode.DebugConfigurationProvider
{
  /** F5 without a launch.json is about the file that is open. */
  resolveDebugConfiguration(
    folder: vscode.WorkspaceFolder | undefined,
    config: vscode.DebugConfiguration
  ): vscode.DebugConfiguration {
    const document = vscode.window.activeTextEditor?.document;
    const open = document?.languageId === "hidl" ? document.uri.fsPath : undefined;
    return {
      ...config,
      type: "hidl",
      request: "launch",
      name: config.name || "HIDL",
      program: config.program ?? open ?? folder?.uri.fsPath,
    };
  }

  createDebugAdapterDescriptor(
    session: vscode.DebugSession
  ): vscode.ProviderResult<vscode.DebugAdapterDescriptor> {
    const program = session.configuration.program;
    const args = program ? ["debug", String(program)] : ["debug"];
    const cwd = session.workspaceFolder?.uri.fsPath;
    return new vscode.DebugAdapterExecutable(hidl(), args, { cwd });
  }
}

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  const serverOptions: ServerOptions = {
    command: hidl(),
    args: ["lsp"],
    transport: TransportKind.stdio,
  };

  const clientOptions: LanguageClientOptions = {
    documentSelector: [{ scheme: "file", language: "hidl" }],
    synchronize: {
      fileEvents: vscode.workspace.createFileSystemWatcher("**/*.hor"),
    },
  };

  client = new LanguageClient(
    "hidl",
    "HIDL Language Server",
    serverOptions,
    clientOptions
  );

  const debug = new Debugger();
  context.subscriptions.push(
    vscode.debug.registerDebugAdapterDescriptorFactory("hidl", debug),
    vscode.debug.registerDebugConfigurationProvider("hidl", debug)
  );

  await client.start();
}

export async function deactivate(): Promise<void> {
  if (client) {
    await client.stop();
    client = undefined;
  }
}
