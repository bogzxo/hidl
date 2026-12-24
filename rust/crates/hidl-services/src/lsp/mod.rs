//! Standard Language Server Protocol (LSP 3.17) server for HIDL v1 (WP-3.7).
//!
//! Backed directly by [`crate::Analysis`] (Salsa incremental queries) and the
//! WP-3.8 completion catalogue + static editor features. Supports stdio and
//! loopback-only TCP transports with zero external runtime dependencies.
#[doc = include_str!("../../../../../docs/agent/language/hex-protocol.md")]
pub mod hex;
pub mod json;
pub mod uri;
pub mod wire;

pub use hex::{HEX_PROTOCOL_VERSION, HexError, hex_capabilities};
pub use wire::{LspListener, read_message, serve_lsp, serve_lsp_io, serve_lsp_tcp, write_message};

use crate::{
    Analysis,
    analysis::{
        AssetEntry, CallHierarchyItem, CodeAction, Completion, CompletionKind, ComponentKindMeta,
        Context, DocumentSymbol, Edit, HostBindingKind, HostBindingMeta, HostContractMeta,
        InlayHintKind, Knowledge, LocaleEntry, Location, Mistakes, Position, Range, RgbaColor,
        SEMANTIC_TOKEN_MODIFIERS, SEMANTIC_TOKEN_TYPES, SelectionRange, SymbolKind, ThemeColor,
        WorkspaceEdit, color_presentations,
    },
};
use json::Json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::PathBuf,
};
use uri::WorkspacePaths;

const ERR_INVALID_REQUEST: i64 = -32600;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_INTERNAL: i64 = -32603;
const ERR_NOT_INITIALIZED: i64 = -32002;

/// Stateful single-session HIDL LSP server (also usable in-process for testing or embedding).
pub struct LspServer {
    analysis: Analysis,
    paths: WorkspacePaths,
    open_docs: BTreeSet<String>,
    last_completions: Vec<Completion>,
    /// The editor can put the caret somewhere into what it inserts.
    snippets: bool,
    initialized: bool,
    shutting_down: bool,
    /// Client document versions from didOpen/didChange, for versioned `hidl/*` requests.
    client_versions: BTreeMap<String, i64>,
    /// The file and the line where something was typed last.
    written: Option<(String, usize)>,
    /// Asset folders from `initializationOptions.assetRoots`, searched first for thumbnails.
    asset_roots: Vec<PathBuf>,
    /// Typed `error.data` of the request being answered.
    error_data: Option<Json>,
    /// Whether whoever drives the server calls `check_changed` for the files a change leaves unchecked.
    checks_later: bool,
    /// Files changed since they were last checked.
    unchecked: BTreeSet<String>,
}

impl Default for LspServer {
    fn default() -> Self {
        Self::new()
    }
}

impl LspServer {
    pub fn new() -> Self {
        Self {
            analysis: Analysis::new(),
            paths: WorkspacePaths::default(),
            open_docs: BTreeSet::new(),
            last_completions: Vec::new(),
            snippets: false,
            initialized: false,
            shutting_down: false,
            client_versions: BTreeMap::new(),
            written: None,
            asset_roots: Vec::new(),
            error_data: None,
            checks_later: false,
            unchecked: BTreeSet::new(),
        }
    }

    pub fn analysis(&self) -> &Analysis {
        &self.analysis
    }

    pub fn analysis_mut(&mut self) -> &mut Analysis {
        &mut self.analysis
    }

    /// Process one JSON-RPC 2.0 message, writing any response or diagnostic notifications
    /// to `output`. Returns `Ok(true)` when the server should exit.
    pub fn handle_message(&mut self, msg: Json, output: &mut impl Write) -> io::Result<bool> {
        let Some(method) = msg.get("method").and_then(Json::as_str).map(str::to_owned) else {
            // Client responses to server-initiated requests (none currently sent) are ignored.
            return Ok(false);
        };
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Json::Null);

        if method == "exit" {
            return Ok(true);
        }

        if let Some(req_id) = id {
            if self.shutting_down {
                send_error(
                    output,
                    req_id,
                    ERR_INVALID_REQUEST,
                    "server is shutting down",
                )?;
                return Ok(false);
            }
            if !self.initialized && method != "initialize" {
                send_error(
                    output,
                    req_id,
                    ERR_NOT_INITIALIZED,
                    "server not initialized",
                )?;
                return Ok(false);
            }
            self.error_data = None;
            match self.handle_request(&method, &params, output) {
                Ok(result) => send_result(output, req_id, result)?,
                Err((code, message)) => {
                    let data = self.error_data.take();
                    send_error_data(output, req_id, code, &message, data)?
                }
            }
        } else if self.initialized {
            self.handle_notification(&method, &params, output)?;
        }
        Ok(false)
    }

    fn handle_request(
        &mut self,
        method: &str,
        params: &Json,
        output: &mut impl Write,
    ) -> Result<Json, (i64, String)> {
        if let Some(result) = self.hex_request(method, params) {
            return result.map_err(|e| {
                self.error_data = Some(e.data());
                (e.code, e.message)
            });
        }
        match method {
            "initialize" => self.req_initialize(params),
            "shutdown" => {
                self.shutting_down = true;
                Ok(Json::Null)
            }
            "textDocument/completion" => self.req_completion(params),
            "completionItem/resolve" => self.req_completion_resolve(params),
            "textDocument/hover" => self.req_hover(params),
            "textDocument/signatureHelp" => self.req_signature_help(params),
            "textDocument/definition" => self.req_definition(params),
            "textDocument/references" => self.req_references(params),
            "textDocument/prepareRename" => self.req_prepare_rename(params),
            "textDocument/rename" => self.req_rename(params),
            "textDocument/documentSymbol" => self.req_document_symbols(params),
            "workspace/symbol" => self.req_workspace_symbols(params),
            "textDocument/formatting" => self.req_formatting(params),
            "textDocument/rangeFormatting" => self.req_formatting(params),
            "textDocument/onTypeFormatting" => self.req_formatting(params),
            "textDocument/semanticTokens/full" => self.req_semantic_tokens(params),
            "textDocument/inlayHint" => self.req_inlay_hints(params),
            "textDocument/inlineValue" => self.req_inline_values(params),
            "textDocument/codeAction" => self.req_code_actions(params),
            "textDocument/codeLens" => self.req_code_lenses(params),
            "textDocument/documentColor" => self.req_document_colors(params),
            "textDocument/colorPresentation" => self.req_color_presentations(params),
            "textDocument/documentLink" => self.req_document_links(params),
            "textDocument/foldingRange" => self.req_folding_ranges(params),
            "textDocument/selectionRange" => self.req_selection_ranges(params),
            "textDocument/linkedEditingRange" => self.req_linked_editing(params),
            "textDocument/prepareCallHierarchy" => self.req_prepare_call_hierarchy(params),
            "callHierarchy/incomingCalls" => self.req_incoming_calls(params),
            "callHierarchy/outgoingCalls" => self.req_outgoing_calls(params),
            "textDocument/diagnostic" => self.req_pull_diagnostics(params),
            "hidl/migrate" => self.req_migrate(params),
            "hidl/updateKnowledge" => {
                self.apply_init_options(params);
                let open: Vec<String> = self.open_docs.iter().cloned().collect();
                for path in open {
                    let _ = self.publish_diagnostics(&path, output);
                }
                let mut ok = Json::object();
                ok.insert("ok", Json::Bool(true));
                Ok(ok)
            }
            _ => Err((
                ERR_METHOD_NOT_FOUND,
                format!("unsupported LSP method '{method}'"),
            )),
        }
    }

    fn handle_notification(
        &mut self,
        method: &str,
        params: &Json,
        output: &mut impl Write,
    ) -> io::Result<()> {
        match method {
            "initialized" | "$/cancelRequest" | "$/setTrace" => {}
            "textDocument/didOpen" => {
                if let Some(doc) = params.get("textDocument")
                    && let (Some(uri), Some(text)) = (
                        doc.get("uri").and_then(Json::as_str),
                        doc.get("text").and_then(Json::as_str),
                    )
                {
                    let vpath = self.paths.uri_to_virtual(uri);
                    if self.analysis.set_file(&vpath, text).is_ok() {
                        if let Some(v) = doc.get("version").and_then(Json::as_i64) {
                            self.client_versions.insert(vpath.clone(), v);
                        }
                        self.open_docs.insert(vpath.clone());
                        self.changed(vpath, output)?;
                    }
                }
            }
            "textDocument/didChange" => {
                if let Some(uri) = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    && let Some(changes) = params.get("contentChanges").and_then(Json::as_array)
                {
                    let vpath = self.paths.uri_to_virtual(uri);
                    for change in changes {
                        let Some(text) = change.get("text").and_then(Json::as_str) else {
                            continue;
                        };
                        if let Some(range_json) = change.get("range")
                            && let Some(range) = parse_range(range_json)
                            && let Ok(mut doc) = self.analysis.document(&vpath)
                        {
                            let line = range.start.line + text.matches('\n').count();
                            self.written = Some((vpath.clone(), line));
                            let version = doc.version();
                            let _ = doc.update(Edit {
                                version,
                                range,
                                replacement: text,
                            });
                        } else {
                            let _ = self.analysis.set_file(&vpath, text);
                        }
                    }
                    if let Some(v) = params
                        .get("textDocument")
                        .and_then(|d| d.get("version"))
                        .and_then(Json::as_i64)
                    {
                        self.client_versions.insert(vpath.clone(), v);
                    }
                    self.open_docs.insert(vpath.clone());
                    self.changed(vpath, output)?;
                }
            }
            "textDocument/didSave" => {
                if let Some(uri) = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                {
                    let vpath = self.paths.uri_to_virtual(uri);
                    self.written = None;
                    if let Some(text) = params.get("text").and_then(Json::as_str) {
                        let _ = self.analysis.set_file(&vpath, text);
                    }
                    self.publish_diagnostics(&vpath, output)?;
                }
            }
            "textDocument/didClose" => {
                if let Some(uri) = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                {
                    let vpath = self.paths.uri_to_virtual(uri);
                    self.open_docs.remove(&vpath);
                    self.unchecked.remove(&vpath);
                    self.client_versions.remove(&vpath);
                    // Reload from disk if file still exists; otherwise clear diagnostics.
                    if let Some(fs_path) = uri::file_uri_to_path(uri)
                        && let Ok(disk_text) = fs::read_to_string(&fs_path)
                    {
                        let _ = self.analysis.set_file(&vpath, disk_text);
                    } else {
                        let _ = self.analysis.remove_file(&vpath);
                        let mut note = Json::object();
                        note.insert("jsonrpc", Json::from("2.0"));
                        note.insert("method", Json::from("textDocument/publishDiagnostics"));
                        let mut p = Json::object();
                        p.insert("uri", Json::from(uri));
                        p.insert("diagnostics", Json::array(vec![]));
                        note.insert("params", p);
                        write_message(output, &note)?;
                    }
                }
            }
            "workspace/didChangeWatchedFiles" => {
                if let Some(changes) = params.get("changes").and_then(Json::as_array) {
                    for change in changes {
                        let Some(uri) = change.get("uri").and_then(Json::as_str) else {
                            continue;
                        };
                        let kind = change.get("type").and_then(Json::as_i64).unwrap_or(2);
                        let vpath = self.paths.uri_to_virtual(uri);
                        if crate::analysis::world::asset_kind(&vpath).is_some() {
                            let _ = self.analysis.set_asset_file(&vpath, kind != 3);
                        } else if kind == 3 {
                            if !self.open_docs.contains(&vpath) {
                                let _ = self.analysis.remove_file(&vpath);
                            }
                        } else if !self.open_docs.contains(&vpath)
                            && let Some(fs_path) = uri::file_uri_to_path(uri)
                            && let Ok(text) = fs::read_to_string(&fs_path)
                        {
                            let _ = self.analysis.set_file(&vpath, text);
                        }
                    }
                    let open: Vec<String> = self.open_docs.iter().cloned().collect();
                    for path in open {
                        self.publish_diagnostics(&path, output)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn req_initialize(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        if let Some(folders) = params.get("workspaceFolders").and_then(Json::as_array) {
            for f in folders {
                if let Some(uri) = f.get("uri").and_then(Json::as_str) {
                    self.paths.add_root_uri(uri);
                }
            }
        }
        if let Some(root_uri) = params.get("rootUri").and_then(Json::as_str) {
            self.paths.add_root_uri(root_uri);
        } else if let Some(root_path) = params.get("rootPath").and_then(Json::as_str) {
            self.paths.add_root_path(root_path.into());
        }

        let can = [
            "capabilities",
            "textDocument",
            "completion",
            "completionItem",
            "snippetSupport",
        ];
        let said = can.iter().try_fold(params, |at, key| at.get(key));
        self.snippets = said.and_then(Json::as_bool) == Some(true);

        self.paths.index_workspace(&mut self.analysis);
        if let Some(opts) = params.get("initializationOptions") {
            self.apply_init_options(opts);
        }
        self.initialized = true;

        let mut capabilities = Json::object();

        let mut sync = Json::object();
        sync.insert("openClose", Json::Bool(true));
        sync.insert("change", Json::Int(2));
        let mut save = Json::object();
        save.insert("includeText", Json::Bool(true));
        sync.insert("save", save);
        capabilities.insert("textDocumentSync", sync);

        let mut comp = Json::object();
        comp.insert("resolveProvider", Json::Bool(true));
        comp.insert(
            "triggerCharacters",
            Json::array(
                [".", ":", "@", "$", "\"", "/", "(", "<", " "]
                    .into_iter()
                    .map(Json::from)
                    .collect(),
            ),
        );
        capabilities.insert("completionProvider", comp);

        capabilities.insert("hoverProvider", Json::Bool(true));

        let mut sig = Json::object();
        sig.insert(
            "triggerCharacters",
            Json::array(vec![Json::from("("), Json::from(",")]),
        );
        capabilities.insert("signatureHelpProvider", sig);

        capabilities.insert("definitionProvider", Json::Bool(true));
        capabilities.insert("referencesProvider", Json::Bool(true));
        capabilities.insert("documentSymbolProvider", Json::Bool(true));
        capabilities.insert("workspaceSymbolProvider", Json::Bool(true));

        let mut rename = Json::object();
        rename.insert("prepareProvider", Json::Bool(true));
        capabilities.insert("renameProvider", rename);

        capabilities.insert("documentFormattingProvider", Json::Bool(true));
        capabilities.insert("documentRangeFormattingProvider", Json::Bool(true));
        let mut on_type = Json::object();
        on_type.insert("firstTriggerCharacter", Json::from(";"));
        on_type.insert(
            "moreTriggerCharacter",
            Json::array(vec![Json::from("}"), Json::from(",")]),
        );
        capabilities.insert("documentOnTypeFormattingProvider", on_type);

        let mut actions = Json::object();
        actions.insert(
            "codeActionKinds",
            Json::array(vec![
                Json::from("quickfix"),
                Json::from("source.fixAll"),
                Json::from("source.fixAll.hidl"),
            ]),
        );
        capabilities.insert("codeActionProvider", actions);

        let mut lens = Json::object();
        lens.insert("resolveProvider", Json::Bool(false));
        capabilities.insert("codeLensProvider", lens);

        capabilities.insert("colorProvider", Json::Bool(true));

        let mut links = Json::object();
        links.insert("resolveProvider", Json::Bool(false));
        capabilities.insert("documentLinkProvider", links);

        capabilities.insert("foldingRangeProvider", Json::Bool(true));
        capabilities.insert("selectionRangeProvider", Json::Bool(true));
        capabilities.insert("linkedEditingRangeProvider", Json::Bool(true));
        capabilities.insert("callHierarchyProvider", Json::Bool(true));
        capabilities.insert("inlayHintProvider", Json::Bool(true));
        capabilities.insert("inlineValueProvider", Json::Bool(true));

        let mut diag = Json::object();
        diag.insert("interFileDependencies", Json::Bool(true));
        diag.insert("workspaceDiagnostics", Json::Bool(false));
        capabilities.insert("diagnosticProvider", diag);

        let mut sem = Json::object();
        sem.insert("legend", semantic_token_legend());
        sem.insert("full", Json::Bool(true));
        capabilities.insert("semanticTokensProvider", sem);

        let mut info = Json::object();
        info.insert("name", Json::from("hidl-lsp"));
        info.insert("version", Json::from(env!("CARGO_PKG_VERSION")));

        let mut experimental = Json::object();
        experimental.insert("hidl", hex::hex_capabilities());
        capabilities.insert("experimental", experimental);

        let mut result = Json::object();
        result.insert("capabilities", capabilities);
        result.insert("serverInfo", info);
        Ok(result)
    }

    fn apply_init_options(&mut self, opts: &Json) {
        let Some(obj) = opts.as_object() else {
            return;
        };
        if let Some(roots) = obj.get("packageRoots").and_then(Json::as_array) {
            let list: Vec<&str> = roots.iter().filter_map(Json::as_str).collect();
            if !list.is_empty() {
                let _ = self.analysis.set_package_roots(&list);
            }
        }
        let mut knowledge: Knowledge = self.analysis.knowledge().clone();
        if let Some(bindings) = obj.get("hostBindings").and_then(Json::as_array) {
            knowledge.host_bindings.clear();
            for item in bindings {
                let Some(name) = item.get("name").and_then(Json::as_str) else {
                    continue;
                };
                let kind = match item.get("kind").and_then(Json::as_str) {
                    Some("effect") => HostBindingKind::Effect,
                    _ => HostBindingKind::Engine,
                };
                let params = item
                    .get("params")
                    .and_then(Json::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|p| {
                                let n = p.get("name").and_then(Json::as_str)?;
                                let t = p.get("type").and_then(Json::as_str).unwrap_or("dynamic");
                                Some((n.to_owned(), t.to_owned()))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let result = item
                    .get("result")
                    .and_then(Json::as_str)
                    .unwrap_or("unit")
                    .to_owned();
                let doc = item.get("doc").and_then(Json::as_str).map(str::to_owned);
                let owner = item
                    .get("owner")
                    .and_then(Json::as_str)
                    .map(str::to_owned)
                    .or_else(|| name.rsplit_once('.').map(|(o, _)| o.to_owned()));
                knowledge.host_bindings.push(HostBindingMeta {
                    name: name.to_owned(),
                    kind,
                    params,
                    result,
                    doc,
                    owner,
                });
            }
        }
        if let Some(contracts) = obj.get("contracts").and_then(Json::as_array) {
            knowledge.contracts.clear();
            for item in contracts {
                if let (Some(name), Some(kind)) = (
                    item.get("name").and_then(Json::as_str),
                    item.get("componentKind").and_then(Json::as_str),
                ) {
                    knowledge.contracts.push(HostContractMeta {
                        name: name.to_owned(),
                        component_kind: kind.to_owned(),
                        doc: item.get("doc").and_then(Json::as_str).map(str::to_owned),
                    });
                }
            }
        }
        if let Some(locales) = obj.get("locales").and_then(Json::as_object) {
            for (k, v) in locales {
                if let Some(text) = v.as_str() {
                    knowledge.locales.insert(
                        k.clone(),
                        LocaleEntry {
                            key: k.clone(),
                            text: text.to_owned(),
                            max_width: None,
                        },
                    );
                } else if let Some(text) = v.get("text").and_then(Json::as_str) {
                    knowledge.locales.insert(
                        k.clone(),
                        LocaleEntry {
                            key: k.clone(),
                            text: text.to_owned(),
                            max_width: v.get("maxWidth").and_then(Json::as_usize),
                        },
                    );
                }
            }
        }
        if let Some(assets) = obj.get("assets").and_then(Json::as_array) {
            knowledge.assets.clear();
            for item in assets {
                if let Some(path) = item.get("path").and_then(Json::as_str) {
                    let kind = item
                        .get("kind")
                        .and_then(Json::as_str)
                        .unwrap_or("asset")
                        .to_owned();
                    knowledge.assets.push(AssetEntry {
                        path: path.to_owned(),
                        kind,
                    });
                }
            }
        }
        if let Some(colors) = obj.get("themeColors").and_then(Json::as_array) {
            knowledge.theme_colors.clear();
            for item in colors {
                if let (Some(name), Some(hex)) = (
                    item.get("name").and_then(Json::as_str),
                    item.get("hex").and_then(Json::as_str),
                ) {
                    knowledge.theme_colors.push(ThemeColor {
                        name: name.to_owned(),
                        hex: hex.to_owned(),
                        recent: item.get("recent").and_then(Json::as_bool).unwrap_or(false),
                    });
                }
            }
        }
        if let Some(kinds) = obj.get("componentKinds").and_then(Json::as_array) {
            let strings = |v: Option<&Json>| -> Vec<String> {
                v.and_then(Json::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Json::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default()
            };
            knowledge.component_kinds = kinds
                .iter()
                .filter_map(|k| {
                    Some(ComponentKindMeta {
                        name: k.get("name").and_then(Json::as_str)?.to_owned(),
                        required_fields: strings(k.get("required")),
                        events: strings(k.get("events")),
                        doc: k.get("doc").and_then(Json::as_str).map(str::to_owned),
                    })
                })
                .collect();
        }
        if let Some(roots) = obj.get("assetRoots").and_then(Json::as_array) {
            self.asset_roots = roots
                .iter()
                .filter_map(Json::as_str)
                .filter_map(|r| {
                    if r.starts_with("file://") {
                        uri::file_uri_to_path(r)
                    } else {
                        let p = PathBuf::from(r);
                        if p.is_absolute() {
                            Some(p)
                        } else {
                            self.paths.roots().first().map(|root| root.join(p))
                        }
                    }
                })
                .collect();
        }
        self.analysis.set_knowledge(knowledge);

        if let Some(ev) = obj.get("runtimeEvidence").and_then(Json::as_object) {
            let counts = ev
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), u32::try_from(v.as_u64()?).ok()?)))
                .collect();
            self.analysis.set_runtime_evidence(counts);
        }
    }

    fn doc_path(&mut self, params: &Json) -> Result<String, (i64, String)> {
        let uri = params
            .get("textDocument")
            .and_then(|d| d.get("uri"))
            .and_then(Json::as_str)
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing textDocument.uri".into()))?;
        Ok(self.paths.uri_to_virtual(uri))
    }

    fn doc_and_pos(&mut self, params: &Json) -> Result<(String, Position), (i64, String)> {
        let path = self.doc_path(params)?;
        let pos = params
            .get("position")
            .and_then(parse_position)
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing position".into()))?;
        Ok((path, pos))
    }

    fn changed(&mut self, vpath: String, output: &mut impl Write) -> io::Result<()> {
        if self.checks_later {
            self.unchecked.insert(vpath);
            return Ok(());
        }
        self.publish_diagnostics(&vpath, output)
    }

    /// Checks the files changed since they were last checked, and says what was found.
    fn check_changed(&mut self, output: &mut impl Write) -> io::Result<()> {
        for path in std::mem::take(&mut self.unchecked) {
            self.publish_diagnostics(&path, output)?;
        }
        Ok(())
    }

    /// Says which mistakes about types there are now, for the open files where they changed.
    fn show_mistakes(&mut self, mistakes: Mistakes, output: &mut impl Write) -> io::Result<()> {
        let before: Vec<_> = self.open_docs.iter().map(|path| self.analysis.type_mistakes(path)).collect();
        self.analysis.set_mistakes(mistakes);
        for (path, before) in self.open_docs.iter().zip(before) {
            if self.analysis.type_mistakes(path) != before {
                self.publish_diagnostics(path, output)?;
            }
        }
        Ok(())
    }

    /// What to show about a file now.
    fn diagnostics(&self, vpath: &str) -> crate::analysis::Result<Vec<crate::analysis::Diagnostic>> {
        let written = self.written.as_ref().filter(|(path, _)| path == vpath);
        self.analysis.diagnostics_while_writing(vpath, written.map(|(_, line)| *line))
    }

    fn publish_diagnostics(&self, vpath: &str, output: &mut impl Write) -> io::Result<()> {
        let diags = self
            .diagnostics(vpath)
            .unwrap_or_default()
            .iter()
            .map(|d| self.diag_to_json(d))
            .collect();
        let mut p = Json::object();
        p.insert("uri", Json::from(self.paths.virtual_to_uri(vpath)));
        p.insert("diagnostics", Json::array(diags));
        let mut note = Json::object();
        note.insert("jsonrpc", Json::from("2.0"));
        note.insert("method", Json::from("textDocument/publishDiagnostics"));
        note.insert("params", p);
        write_message(output, &note)
    }

    fn req_pull_diagnostics(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let items = self
            .diagnostics(&path)
            .map_err(analysis_err)?
            .iter()
            .map(|d| self.diag_to_json(d))
            .collect();
        let mut report = Json::object();
        report.insert("kind", Json::from("full"));
        report.insert("items", Json::array(items));
        Ok(report)
    }

    /// Whether only certain things can follow the spaces in front of the caret: after a colon, and after the `on`
    /// of an event.
    fn waits_for_one(&self, path: &str, pos: Position) -> bool {
        let line = self
            .analysis
            .text(path)
            .ok()
            .and_then(|text| text.lines().nth(pos.line));
        let units = line.unwrap_or("").encode_utf16().take(pos.character);
        let before: String = char::decode_utf16(units)
            .map(|letter| letter.unwrap_or(' '))
            .collect();
        before.trim_end().ends_with(':') || before.trim() == "on"
    }

    fn req_completion(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let (path, pos) = self.doc_and_pos(params)?;
        let typed = params
            .get("context")
            .and_then(|context| context.get("triggerCharacter"));
        if matches!(typed.and_then(Json::as_str), Some(" " | "("))
            && !self.waits_for_one(&path, pos)
        {
            // A space asks for the value behind `layer: ` and the event behind `on `. Anywhere else nobody waits for a
            // list, and behind the bracket of a call Enter would take what nobody asked for.
            self.last_completions.clear();
            let mut list = Json::object();
            list.insert("isIncomplete", Json::Bool(false));
            list.insert("items", Json::array(vec![]));
            return Ok(list);
        }
        let brackets = self.snippets && self.brackets_wanted(&path, pos);
        let items = self
            .analysis
            .completions(&path, pos)
            .map_err(analysis_err)?;
        self.last_completions = items;
        let json_items: Vec<Json> = self
            .last_completions
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let mut o = Json::object();
                o.insert("label", Json::from(item.candidate.label.as_str()));
                o.insert("kind", Json::Int(completion_kind_code(item.candidate.kind)));
                if let Some(detail) = item
                    .candidate
                    .detail
                    .as_deref()
                    .or(item.candidate.ty.as_deref())
                {
                    o.insert("detail", Json::from(detail));
                }
                let (parameters, description) = item.row();
                let mut label = Json::object();
                if let Some(parameters) = parameters {
                    label.insert("detail", Json::from(parameters));
                }
                if let Some(description) = description {
                    label.insert("description", Json::from(description));
                }
                o.insert("labelDetails", label);
                if let Some(doc) = &item.candidate.documentation {
                    o.insert("documentation", markdown_markup(doc));
                }
                let text = item
                    .candidate
                    .insert_text
                    .as_deref()
                    .unwrap_or(item.candidate.label.as_str());
                let called = item.takes_arguments().filter(|_| brackets);
                let text = match called {
                    Some(true) => format!("{text}($0)"),
                    Some(false) => format!("{text}()"),
                    None => text.to_owned(),
                };
                let mut edit = Json::object();
                edit.insert("range", range_to_json(item.replacement));
                edit.insert("newText", Json::from(text));
                o.insert("textEdit", edit);
                let commit: &[&str] = match item.candidate.kind {
                    _ if item.candidate.snippet => &[],
                    CompletionKind::Function => &["("],
                    CompletionKind::Field if item.context == Context::Member => {
                        &[".", ",", ";", ")"]
                    }
                    CompletionKind::Reference | CompletionKind::Struct | CompletionKind::Module => {
                        &["."]
                    }
                    _ => &[],
                };
                if !commit.is_empty() {
                    let commit = commit.iter().map(|letter| Json::from(*letter)).collect();
                    o.insert("commitCharacters", Json::array(commit));
                }
                if item.candidate.snippet || called.is_some() {
                    o.insert("insertTextFormat", Json::Int(2));
                }
                if !item.candidate.additional_edits.is_empty() {
                    let edits = item
                        .candidate
                        .additional_edits
                        .iter()
                        .map(|(r, t)| {
                            let mut te = Json::object();
                            te.insert("range", range_to_json(*r));
                            te.insert("newText", Json::from(t.as_str()));
                            te
                        })
                        .collect();
                    o.insert("additionalTextEdits", Json::array(edits));
                }
                o.insert("sortText", Json::from(format!("{idx:05}")));
                let mut data = Json::object();
                data.insert("index", Json::from(idx));
                if let Some(cid) = item.candidate.catalogue_id {
                    data.insert("catalogueId", Json::from(cid));
                }
                o.insert("data", data);
                o
            })
            .collect();
        let mut list = Json::object();
        list.insert("isIncomplete", Json::Bool(false));
        list.insert("items", Json::array(json_items));
        Ok(list)
    }

    /// Whether what is called gets its brackets: they aren't there already.
    fn brackets_wanted(&self, path: &str, pos: Position) -> bool {
        let text = self.analysis.text(path).unwrap_or("");
        let at = self.analysis.offset(path, pos).unwrap_or(text.len());
        let rest = text[at..].trim_start_matches(|ch: char| ch.is_alphanumeric() || ch == '_');
        !rest.starts_with('(')
    }

    fn req_completion_resolve(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let mut item = params.clone();
        if let Some(idx) = params
            .get("data")
            .and_then(|d| d.get("index"))
            .and_then(Json::as_usize)
            && let Some(comp) = self.last_completions.get(idx)
            && let Ok(detail) = self.analysis.resolve_completion(comp)
        {
            item.insert("detail", Json::from(detail.declaration));
            if let Some(doc) = detail.documentation {
                item.insert("documentation", markdown_markup(&doc));
            }
        }
        Ok(item)
    }

    fn req_hover(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let (path, pos) = self.doc_and_pos(params)?;
        let Some(hover) = self.analysis.hover(&path, pos).map_err(analysis_err)? else {
            return Ok(Json::Null);
        };
        let mut md = format!("```hidl\n{}\n```", hover.declaration);
        if let Some(doc) = hover.documentation {
            md.push_str("\n\n");
            md.push_str(&doc);
        }
        let mut res = Json::object();
        res.insert("contents", markdown_markup(&md));
        Ok(res)
    }

    fn req_signature_help(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let (path, pos) = self.doc_and_pos(params)?;
        let Some(help) = self
            .analysis
            .signature_help(&path, pos)
            .map_err(analysis_err)?
        else {
            return Ok(Json::Null);
        };
        let sigs = help
            .signatures
            .into_iter()
            .map(|s| {
                let mut o = Json::object();
                o.insert("label", Json::from(s.label));
                if let Some(doc) = s.documentation {
                    o.insert("documentation", markdown_markup(&doc));
                }
                let ps = s
                    .parameters
                    .into_iter()
                    .map(|p| {
                        let mut po = Json::object();
                        po.insert("label", Json::from(p.label));
                        po
                    })
                    .collect();
                o.insert("parameters", Json::array(ps));
                o
            })
            .collect();
        let mut res = Json::object();
        res.insert("signatures", Json::array(sigs));
        res.insert("activeSignature", Json::from(help.active_signature));
        res.insert("activeParameter", Json::from(help.active_parameter));
        Ok(res)
    }

    fn req_definition(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let (path, pos) = self.doc_and_pos(params)?;
        let Some(loc) = self.analysis.goto(&path, pos).map_err(analysis_err)? else {
            return Ok(Json::Null);
        };
        Ok(self.location_to_json(&loc))
    }

    fn req_references(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let (path, pos) = self.doc_and_pos(params)?;
        let include_decl = params
            .get("context")
            .and_then(|c| c.get("includeDeclaration"))
            .and_then(Json::as_bool)
            .unwrap_or(true);
        let decl = if !include_decl {
            self.analysis.goto(&path, pos).ok().flatten()
        } else {
            None
        };
        let refs = self
            .analysis
            .references(&path, pos)
            .map_err(analysis_err)?
            .into_iter()
            .filter(|loc| decl.as_ref() != Some(loc))
            .map(|loc| self.location_to_json(&loc))
            .collect();
        Ok(Json::array(refs))
    }

    fn req_prepare_rename(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let (path, pos) = self.doc_and_pos(params)?;
        let Some((range, placeholder)) = self
            .analysis
            .prepare_rename(&path, pos)
            .map_err(analysis_err)?
        else {
            return Ok(Json::Null);
        };
        let mut o = Json::object();
        o.insert("range", range_to_json(range));
        o.insert("placeholder", Json::from(placeholder));
        Ok(o)
    }

    fn req_rename(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let (path, pos) = self.doc_and_pos(params)?;
        let new_name = params
            .get("newName")
            .and_then(Json::as_str)
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing newName".into()))?;
        let Some(edit) = self
            .analysis
            .rename(&path, pos, new_name)
            .map_err(analysis_err)?
        else {
            return Ok(Json::Null);
        };
        Ok(self.workspace_edit_to_json(&edit))
    }

    fn req_document_symbols(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let syms = self
            .analysis
            .document_symbols(&path)
            .map_err(analysis_err)?;
        Ok(Json::array(syms.iter().map(doc_symbol_to_json).collect()))
    }

    fn req_workspace_symbols(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let query = params.get("query").and_then(Json::as_str).unwrap_or("");
        let syms = self
            .analysis
            .workspace_symbols(query)
            .map_err(analysis_err)?;
        let arr = syms
            .into_iter()
            .map(|s| {
                let mut o = Json::object();
                o.insert("name", Json::from(s.name));
                o.insert("kind", Json::Int(symbol_kind_code(s.kind)));
                o.insert("location", self.location_to_json(&s.location));
                o
            })
            .collect();
        Ok(Json::array(arr))
    }

    fn req_formatting(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let original = self.analysis.text(&path).map_err(analysis_err)?.to_owned();
        let formatted = self.analysis.format(&path).map_err(analysis_err)?;
        if formatted == original {
            return Ok(Json::array(vec![]));
        }
        let end = self
            .analysis
            .position(&path, original.len())
            .map_err(analysis_err)?;
        let mut edit = Json::object();
        edit.insert(
            "range",
            range_to_json(Range {
                start: Position::new(0, 0),
                end,
            }),
        );
        edit.insert("newText", Json::from(formatted));
        Ok(Json::array(vec![edit]))
    }

    fn req_semantic_tokens(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let tokens = self.analysis.semantic_tokens(&path).map_err(analysis_err)?;
        let mut data = Vec::with_capacity(tokens.len() * 5);
        let mut prev_line = 0usize;
        let mut prev_start = 0usize;
        for tok in tokens {
            let delta_line = tok.line.saturating_sub(prev_line);
            let delta_start = if delta_line == 0 {
                tok.start.saturating_sub(prev_start)
            } else {
                tok.start
            };
            data.push(Json::from(delta_line));
            data.push(Json::from(delta_start));
            data.push(Json::from(tok.length));
            data.push(Json::from(tok.token_type));
            data.push(Json::from(tok.modifiers));
            prev_line = tok.line;
            prev_start = tok.start;
        }
        let mut res = Json::object();
        res.insert("data", Json::array(data));
        // Hex requests the legend alongside raw spans so custom types and modifiers survive decoding.
        if params.get("includeLegend").and_then(Json::as_bool) == Some(true) {
            res.insert("legend", semantic_token_legend());
        }
        Ok(res)
    }

    fn req_inlay_hints(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let range = params.get("range").and_then(parse_range).unwrap_or(Range {
            start: Position::new(0, 0),
            end: Position::new(usize::MAX / 2, 0),
        });
        let hints = self
            .analysis
            .inlay_hints(&path, range)
            .map_err(analysis_err)?;
        let arr = hints
            .into_iter()
            .map(|h| {
                let mut o = Json::object();
                o.insert("position", pos_to_json(h.position));
                o.insert("label", Json::from(h.label));
                o.insert(
                    "kind",
                    Json::Int(match h.kind {
                        InlayHintKind::Type => 1,
                        InlayHintKind::Parameter => 2,
                        InlayHintKind::Info => 1,
                    }),
                );
                o
            })
            .collect();
        Ok(Json::array(arr))
    }

    fn req_code_actions(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let range = params
            .get("range")
            .and_then(parse_range)
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing range".into()))?;
        let actions = self
            .analysis
            .code_actions(&path, range)
            .map_err(analysis_err)?;
        Ok(Json::array(
            actions
                .iter()
                .map(|a| self.code_action_to_json(a))
                .collect(),
        ))
    }

    fn req_code_lenses(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let lenses = self.analysis.code_lenses(&path).map_err(analysis_err)?;
        let arr = lenses
            .into_iter()
            .map(|l| {
                let mut cmd = Json::object();
                cmd.insert("title", Json::from(l.title));
                cmd.insert("command", Json::from(l.command));
                cmd.insert(
                    "arguments",
                    Json::array(l.arguments.into_iter().map(Json::from).collect()),
                );
                let mut o = Json::object();
                o.insert("range", range_to_json(l.range));
                o.insert("command", cmd);
                o
            })
            .collect();
        Ok(Json::array(arr))
    }

    fn req_document_colors(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let colors = self.analysis.document_colors(&path).map_err(analysis_err)?;
        let arr = colors
            .into_iter()
            .map(|c| {
                let mut col = Json::object();
                col.insert("red", Json::from(c.color.r));
                col.insert("green", Json::from(c.color.g));
                col.insert("blue", Json::from(c.color.b));
                col.insert("alpha", Json::from(c.color.a));
                let mut o = Json::object();
                o.insert("range", range_to_json(c.range));
                o.insert("color", col);
                o
            })
            .collect();
        Ok(Json::array(arr))
    }

    fn req_color_presentations(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let col = params
            .get("color")
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing color".into()))?;
        let rgba = RgbaColor {
            r: col.get("red").and_then(Json::as_f64).unwrap_or(0.0),
            g: col.get("green").and_then(Json::as_f64).unwrap_or(0.0),
            b: col.get("blue").and_then(Json::as_f64).unwrap_or(0.0),
            a: col.get("alpha").and_then(Json::as_f64).unwrap_or(1.0),
        };
        let range = params.get("range").and_then(parse_range);
        let arr = color_presentations(rgba)
            .into_iter()
            .map(|label| {
                let mut o = Json::object();
                if let Some(r) = range {
                    let mut te = Json::object();
                    te.insert("range", range_to_json(r));
                    te.insert("newText", Json::from(label.as_str()));
                    o.insert("textEdit", te);
                }
                o.insert("label", Json::from(label));
                o
            })
            .collect();
        Ok(Json::array(arr))
    }

    fn req_document_links(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let links = self.analysis.document_links(&path).map_err(analysis_err)?;
        let arr = links
            .into_iter()
            .map(|l| {
                let mut o = Json::object();
                o.insert("range", range_to_json(l.range));
                o.insert("target", Json::from(self.paths.virtual_to_uri(&l.target)));
                if let Some(tip) = l.tooltip {
                    o.insert("tooltip", Json::from(tip));
                }
                o
            })
            .collect();
        Ok(Json::array(arr))
    }

    fn req_folding_ranges(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let ranges = self.analysis.folding_ranges(&path).map_err(analysis_err)?;
        let arr = ranges
            .into_iter()
            .map(|r| {
                let mut o = Json::object();
                o.insert("startLine", Json::from(r.start_line));
                o.insert("endLine", Json::from(r.end_line));
                o.insert(
                    "kind",
                    Json::from(match r.kind {
                        crate::analysis::FoldingKind::Comment => "comment",
                        crate::analysis::FoldingKind::Imports => "imports",
                        crate::analysis::FoldingKind::Region => "region",
                    }),
                );
                o
            })
            .collect();
        Ok(Json::array(arr))
    }

    fn req_selection_ranges(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let positions: Vec<Position> = params
            .get("positions")
            .and_then(Json::as_array)
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing positions".into()))?
            .iter()
            .filter_map(parse_position)
            .collect();
        let ranges = self
            .analysis
            .selection_ranges(&path, &positions)
            .map_err(analysis_err)?;
        Ok(Json::array(
            ranges.iter().map(selection_range_to_json).collect(),
        ))
    }

    fn req_linked_editing(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let (path, pos) = self.doc_and_pos(params)?;
        let Some(ranges) = self
            .analysis
            .linked_editing_ranges(&path, pos)
            .map_err(analysis_err)?
        else {
            return Ok(Json::Null);
        };
        let mut o = Json::object();
        o.insert(
            "ranges",
            Json::array(ranges.into_iter().map(range_to_json).collect()),
        );
        Ok(o)
    }

    fn req_prepare_call_hierarchy(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let (path, pos) = self.doc_and_pos(params)?;
        let Some(item) = self
            .analysis
            .prepare_call_hierarchy(&path, pos)
            .map_err(analysis_err)?
        else {
            return Ok(Json::Null);
        };
        Ok(Json::array(vec![self.call_item_to_json(&item)]))
    }

    fn req_incoming_calls(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let item = self.parse_call_item(params)?;
        let calls = self.analysis.incoming_calls(&item).map_err(analysis_err)?;
        let arr = calls
            .into_iter()
            .map(|c| {
                let mut o = Json::object();
                o.insert("from", self.call_item_to_json(&c.item));
                o.insert(
                    "fromRanges",
                    Json::array(c.from_ranges.into_iter().map(range_to_json).collect()),
                );
                o
            })
            .collect();
        Ok(Json::array(arr))
    }

    fn req_outgoing_calls(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let item = self.parse_call_item(params)?;
        let calls = self.analysis.outgoing_calls(&item).map_err(analysis_err)?;
        let arr = calls
            .into_iter()
            .map(|c| {
                let mut o = Json::object();
                o.insert("to", self.call_item_to_json(&c.item));
                o.insert(
                    "fromRanges",
                    Json::array(c.from_ranges.into_iter().map(range_to_json).collect()),
                );
                o
            })
            .collect();
        Ok(Json::array(arr))
    }

    fn req_migrate(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let src = self.analysis.text(&path).map_err(analysis_err)?;
        let (migrated, notes) = crate::migrate(src);
        let note_json = notes
            .into_iter()
            .map(|n| {
                let mut o = Json::object();
                o.insert("line", Json::from(n.line));
                o.insert("kind", Json::from(format!("{:?}", n.kind)));
                o.insert("message", Json::from(n.message));
                o
            })
            .collect();
        let mut res = Json::object();
        res.insert("source", Json::from(migrated));
        res.insert("notes", Json::array(note_json));
        Ok(res)
    }

    fn parse_call_item(&mut self, params: &Json) -> Result<CallHierarchyItem, (i64, String)> {
        let item = params
            .get("item")
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing item".into()))?;
        let uri = item
            .get("uri")
            .and_then(Json::as_str)
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing item.uri".into()))?;
        let name = item
            .get("name")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_owned();
        let range = item
            .get("range")
            .and_then(parse_range)
            .ok_or_else(|| (ERR_INVALID_PARAMS, "missing item.range".into()))?;
        let selection_range = item
            .get("selectionRange")
            .and_then(parse_range)
            .unwrap_or(range);
        Ok(CallHierarchyItem {
            name,
            detail: None,
            kind: SymbolKind::Function,
            path: self.paths.uri_to_virtual(uri),
            range,
            selection_range,
        })
    }

    fn call_item_to_json(&self, item: &CallHierarchyItem) -> Json {
        let mut o = Json::object();
        o.insert("name", Json::from(item.name.as_str()));
        if let Some(detail) = &item.detail {
            o.insert("detail", Json::from(detail.as_str()));
        }
        o.insert("kind", Json::Int(symbol_kind_code(item.kind)));
        o.insert("uri", Json::from(self.paths.virtual_to_uri(&item.path)));
        o.insert("range", range_to_json(item.range));
        o.insert("selectionRange", range_to_json(item.selection_range));
        o
    }

    fn diag_to_json(&self, d: &crate::analysis::Diagnostic) -> Json {
        let mut o = Json::object();
        o.insert("range", range_to_json(d.location.range));
        o.insert("severity", Json::Int(i64::from(d.severity.lsp_code())));
        o.insert("code", Json::from(d.code));
        if d.code.starts_with('P') {
            let mut desc = Json::object();
            desc.insert(
                "href",
                Json::from(format!(
                    "https://horizon.dev/docs/hidl/diagnostics/{}",
                    d.code
                )),
            );
            o.insert("codeDescription", desc);
        }
        o.insert("source", Json::from("hidl"));
        let mut message = d.message.clone();
        // A suggestion is either the name that was probably meant or a sentence of its own.
        match &d.suggestion {
            Some(name) if crate::analysis::is_safe_token_suggestion(name) && !message.contains("Did you mean") => {
                message.push_str(&format!(" Did you mean '{name}'?"));
            }
            _ => {}
        }
        if let Some(cost) = &d.cost {
            message.push_str(&format!(" [cost: {cost}]"));
        }
        if let Some(help) = &d.help {
            message.push_str(&format!("\nhelp: {help}"));
        }
        o.insert("message", Json::from(message));

        let mut rel = Vec::new();
        for (loc, rel_msg) in &d.related_messages {
            let mut r = Json::object();
            r.insert("location", self.location_to_json(loc));
            r.insert("message", Json::from(rel_msg.as_str()));
            rel.push(r);
        }
        for loc in &d.related {
            if !d.related_messages.iter().any(|(rm_loc, _)| rm_loc == loc) {
                let mut r = Json::object();
                r.insert("location", self.location_to_json(loc));
                r.insert("message", Json::from("related site"));
                rel.push(r);
            }
        }
        if !rel.is_empty() {
            o.insert("relatedInformation", Json::array(rel));
        }
        if d.cost.is_some() || d.help.is_some() || d.hot || !d.fixes.is_empty() {
            let mut data = Json::object();
            if let Some(cost) = &d.cost {
                data.insert("cost", Json::from(cost.as_str()));
            }
            if let Some(help) = &d.help {
                data.insert("help", Json::from(help.as_str()));
            }
            if d.hot {
                data.insert("hot", Json::Bool(true));
            }
            if !d.fixes.is_empty() {
                let fix_titles = d
                    .fixes
                    .iter()
                    .map(|f| Json::from(f.title.as_str()))
                    .collect();
                data.insert("fixes", Json::array(fix_titles));
            }
            o.insert("data", data);
        }
        o
    }

    fn location_to_json(&self, loc: &Location) -> Json {
        let mut o = Json::object();
        o.insert("uri", Json::from(self.paths.virtual_to_uri(&loc.path)));
        o.insert("range", range_to_json(loc.range));
        o
    }

    fn workspace_edit_to_json(&self, edit: &WorkspaceEdit) -> Json {
        let mut changes = Json::object();
        for (path, edits) in &edit.changes {
            let arr = edits
                .iter()
                .map(|e| {
                    let mut te = Json::object();
                    te.insert("range", range_to_json(e.range));
                    te.insert("newText", Json::from(e.new_text.as_str()));
                    te
                })
                .collect();
            changes.insert(self.paths.virtual_to_uri(path), Json::array(arr));
        }
        let mut o = Json::object();
        o.insert("changes", changes);
        o
    }

    fn code_action_to_json(&self, action: &CodeAction) -> Json {
        let mut o = Json::object();
        o.insert("title", Json::from(action.title.as_str()));
        o.insert("kind", Json::from(action.kind));
        o.insert("isPreferred", Json::Bool(action.is_preferred));
        o.insert("edit", self.workspace_edit_to_json(&action.edit));
        o
    }
}

fn send_result(output: &mut impl Write, id: Json, result: Json) -> io::Result<()> {
    let mut res = Json::object();
    res.insert("jsonrpc", Json::from("2.0"));
    res.insert("id", id);
    res.insert("result", result);
    write_message(output, &res)
}

fn send_error(output: &mut impl Write, id: Json, code: i64, message: &str) -> io::Result<()> {
    send_error_data(output, id, code, message, None)
}

fn send_error_data(
    output: &mut impl Write,
    id: Json,
    code: i64,
    message: &str,
    data: Option<Json>,
) -> io::Result<()> {
    let mut err = Json::object();
    err.insert("code", Json::Int(code));
    err.insert("message", Json::from(message));
    if let Some(data) = data {
        err.insert("data", data);
    }
    let mut res = Json::object();
    res.insert("jsonrpc", Json::from("2.0"));
    res.insert("id", id);
    res.insert("error", err);
    write_message(output, &res)
}

fn analysis_err(err: crate::analysis::Error) -> (i64, String) {
    if err == crate::analysis::Error::NameTaken {
        return (
            ERR_INVALID_PARAMS,
            "something here already has that name".into(),
        );
    }
    (ERR_INTERNAL, format!("analysis error: {err:?}"))
}

fn parse_position(v: &Json) -> Option<Position> {
    Some(Position::new(
        v.get("line")?.as_usize()?,
        v.get("character")?.as_usize()?,
    ))
}

fn parse_range(v: &Json) -> Option<Range> {
    Some(Range {
        start: parse_position(v.get("start")?)?,
        end: parse_position(v.get("end")?)?,
    })
}

fn pos_to_json(p: Position) -> Json {
    let mut o = Json::object();
    o.insert("line", Json::from(p.line));
    o.insert("character", Json::from(p.character));
    o
}

fn range_to_json(r: Range) -> Json {
    let mut o = Json::object();
    o.insert("start", pos_to_json(r.start));
    o.insert("end", pos_to_json(r.end));
    o
}

impl LspServer {
    fn req_inline_values(&mut self, params: &Json) -> Result<Json, (i64, String)> {
        let path = self.doc_path(params)?;
        let range = params.get("range").and_then(parse_range).unwrap_or(Range {
            start: Position::new(0, 0),
            end: Position::new(usize::MAX, usize::MAX),
        });
        let values = self
            .analysis
            .inline_values(&path, range)
            .map_err(analysis_err)?;
        Ok(Json::array(
            values
                .into_iter()
                .map(|iv| {
                    let mut o = Json::object();
                    o.insert("range", range_to_json(iv.range));
                    o.insert("text", Json::from(iv.text));
                    o
                })
                .collect(),
        ))
    }
}

fn markdown_markup(text: &str) -> Json {
    let mut o = Json::object();
    o.insert("kind", Json::from("markdown"));
    o.insert("value", Json::from(text));
    o
}

fn doc_symbol_to_json(sym: &DocumentSymbol) -> Json {
    let mut o = Json::object();
    o.insert("name", Json::from(sym.name.as_str()));
    if let Some(detail) = &sym.detail {
        o.insert("detail", Json::from(detail.as_str()));
    }
    o.insert("kind", Json::Int(symbol_kind_code(sym.kind)));
    o.insert("range", range_to_json(sym.range));
    o.insert("selectionRange", range_to_json(sym.selection_range));
    if !sym.children.is_empty() {
        o.insert(
            "children",
            Json::array(sym.children.iter().map(doc_symbol_to_json).collect()),
        );
    }
    o
}

fn selection_range_to_json(sr: &SelectionRange) -> Json {
    let mut o = Json::object();
    o.insert("range", range_to_json(sr.range));
    if let Some(parent) = &sr.parent {
        o.insert("parent", selection_range_to_json(parent));
    }
    o
}

fn symbol_kind_code(kind: SymbolKind) -> i64 {
    match kind {
        SymbolKind::Namespace => 3,
        SymbolKind::Class => 5,
        SymbolKind::Method => 6,
        SymbolKind::Property => 7,
        SymbolKind::Field => 8,
        SymbolKind::Enum => 10,
        SymbolKind::Interface => 11,
        SymbolKind::Function => 12,
        SymbolKind::Variable => 13,
        SymbolKind::Constant => 14,
        SymbolKind::Object => 19,
        SymbolKind::EnumMember => 22,
        SymbolKind::Struct => 23,
        SymbolKind::Event => 24,
    }
}

fn completion_kind_code(kind: CompletionKind) -> i64 {
    match kind {
        CompletionKind::Text => 1,
        CompletionKind::Function => 3,
        CompletionKind::Field => 5,
        CompletionKind::Variable => 6,
        CompletionKind::Class => 7,
        CompletionKind::Interface => 8,
        CompletionKind::Module => 9,
        CompletionKind::Unit => 11,
        CompletionKind::Value => 12,
        CompletionKind::Enum => 13,
        CompletionKind::Keyword => 14,
        CompletionKind::Snippet => 15,
        CompletionKind::Color => 16,
        CompletionKind::File => 17,
        CompletionKind::Reference => 18,
        CompletionKind::EnumMember => 20,
        CompletionKind::Constant => 21,
        CompletionKind::Struct | CompletionKind::Style => 22,
        CompletionKind::Event => 23,
        CompletionKind::Annotation => 24,
    }
}

fn semantic_token_legend() -> Json {
    let mut legend = Json::object();
    legend.insert(
        "tokenTypes",
        Json::array(
            SEMANTIC_TOKEN_TYPES
                .iter()
                .map(|s| Json::from(*s))
                .collect(),
        ),
    );
    legend.insert(
        "tokenModifiers",
        Json::array(
            SEMANTIC_TOKEN_MODIFIERS
                .iter()
                .map(|s| Json::from(*s))
                .collect(),
        ),
    );
    legend
}
