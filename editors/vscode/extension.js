// Starts `sealconf lsp`, which finds the mistakes. The highlighting works without it.
const { window, workspace } = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;
// Starting and stopping must not overlap, so each waits for the one before.
let pending = Promise.resolve();

async function stop() {
    const old = client;
    client = undefined;
    // This fails if the server never started, and then there is nothing to stop.
    await old?.dispose().catch(() => {});
}

async function start(context) {
    await stop();
    const command = workspace.getConfiguration("sealconf").get("path") || "sealconf";
    client = new LanguageClient(
        "sealconf",
        "Seal Config",
        // The folder matters on Windows, which looks there for the program first:
        // it must not be a folder that the user has only opened.
        { command, args: ["lsp"], options: { cwd: context.extensionPath } },
        {
            documentSelector: [{ language: "sealconf" }],
            initializationOptions: {
                template: workspace.getConfiguration("sealconf").get("template"),
            },
            synchronize: {
                configurationSection: "sealconf",
                fileEvents: workspace.createFileSystemWatcher("**/*.{slcft,slcf}"),
            },
        },
    );
    try {
        await client.start();
    } catch (error) {
        await stop();
        window.showWarningMessage(
            `Seal Config cannot check files for mistakes, because "${command}" did not start. ` +
                `Install sealconf, or set "sealconf.path". (${error.message ?? error})`,
        );
    }
}

exports.activate = (context) => {
    const restart = () => (pending = pending.then(() => start(context)));
    context.subscriptions.push(
        workspace.onDidChangeConfiguration((event) => {
            if (event.affectsConfiguration("sealconf.path")) {
                restart();
            }
        }),
    );
    return restart();
};

exports.deactivate = () => pending.then(stop);
