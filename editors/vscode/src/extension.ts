import * as vscode from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  TransportKind,
} from "vscode-languageclient/node";

let client: LanguageClient | undefined;

class HidlDebugAdapterDescriptorFactory
  implements vscode.DebugAdapterDescriptorFactory
{
  createDebugAdapterDescriptor(
    session: vscode.DebugSession
  ): vscode.ProviderResult<vscode.DebugAdapterDescriptor> {
    const config = vscode.workspace.getConfiguration("hidl");
    const command = config.get<string>("serverPath", "hidl");

    if (session.configuration.request === "attach" && session.configuration.address) {
      const [host, portStr] = String(session.configuration.address).split(":");
      const port = Number(portStr ?? 4711);
      return new vscode.DebugAdapterServer(port, host || "127.0.0.1");
    }

    const args = ["debug", "--dap"];
    if (session.configuration.program) {
      args.push(String(session.configuration.program));
    }
    if (session.configuration.enableTimeTravel) {
      args.push("--time-travel");
    }
    return new vscode.DebugAdapterExecutable(command, args);
  }
}

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  const config = vscode.workspace.getConfiguration("hidl");
  const serverPath = config.get<string>("serverPath", "hidl");

  const serverOptions: ServerOptions = {
    command: serverPath,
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

  context.subscriptions.push(
    vscode.debug.registerDebugAdapterDescriptorFactory(
      "hidl",
      new HidlDebugAdapterDescriptorFactory()
    )
  );

  context.subscriptions.push(
    vscode.commands.registerCommand("hidl.expandMacro", async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor || !client) {
        return;
      }
      const params = {
        textDocument: { uri: editor.document.uri.toString() },
        position: {
          line: editor.selection.active.line,
          character: editor.selection.active.character,
        },
      };
      const result = (await client.sendRequest("hidl/expandMacro", params)) as {
        expansion: { name: string; expandedSource: string } | null;
      };
      if (!result?.expansion) {
        vscode.window.showInformationMessage("No macro expansion at cursor.");
        return;
      }
      const doc = await vscode.workspace.openTextDocument({
        language: "hidl",
        content: `// Expansion of ${result.expansion.name}\n${result.expansion.expandedSource}\n`,
      });
      await vscode.window.showTextDocument(doc, vscode.ViewColumn.Beside);
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand("hidl.format", async () => {
      await vscode.commands.executeCommand("editor.action.formatDocument");
    })
  );

  await client.start();
}

export async function deactivate(): Promise<void> {
  if (client) {
    await client.stop();
    client = undefined;
  }
}
