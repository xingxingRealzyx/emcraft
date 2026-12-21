import AppKit
import UniformTypeIdentifiers
import WebKit

@MainActor
final class Desktop: NSObject, NSApplicationDelegate, NSWindowDelegate, WKScriptMessageHandler,
                     WKNavigationDelegate, WKUIDelegate {
    private var window: NSWindow!
    private var web: WKWebView!
    private var pendingFile: URL?
    private var ready = false
    private var active: SolverJob?
    // Never replace the original field result with a transformed spectrum.
    private var boardReport: String?
    private var exampleReport: String?
    private var quitPending = false
    private var reloadPending = false
    private var showingPanel = false
    private let index = Bundle.main.resourceURL!.appendingPathComponent("ui/index.html")
    private let project = UTType(exportedAs: "com.xingxingrealzyx.emcraft.project", conformingTo: .json)

    func applicationDidFinishLaunching(_ notification: Notification) {
        makeMenu()
        let screen = NSScreen.main?.visibleFrame.size ?? NSSize(width: 1440, height: 900)
        let maxWidth = max(1, screen.width - 16), maxHeight = max(1, screen.height - 52)
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: min(1400, maxWidth), height: min(900, maxHeight)),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        window.title = "EMCraft"
        window.delegate = self
        window.isReleasedWhenClosed = false
        window.contentMinSize = NSSize(width: min(1024, maxWidth), height: min(700, maxHeight))
        window.center()

        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        config.userContentController.add(self, name: "emcraft")
        WorkbenchAppearance.current.apply(to: config.userContentController)
        web = WKWebView(frame: .zero, configuration: config)
        web.navigationDelegate = self
        web.uiDelegate = self
        web.underPageBackgroundColor = .windowBackgroundColor
        window.contentView = web
        #if WORKBENCH_TEST
        window.setContentSize(NSSize(width: 1440, height: 900))
        window.alphaValue = 0
        window.orderBack(nil)
        DispatchQueue.main.asyncAfter(deadline: .now() + 180) {
            fputs("EMCraft desktop test timed out\n", stderr)
            exit(1)
        }
        #else
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        #endif
        web.loadFileURL(index, allowingReadAccessTo: index.deletingLastPathComponent())
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard canDiscard() else { return .terminateCancel }
        guard let active else { return .terminateNow }
        // Keep the event loop responsive until the child has been reaped.
        quitPending = true
        active.cancel()
        return .terminateLater
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool { canDiscard() }

    private func canDiscard() -> Bool {
        guard window?.isDocumentEdited == true else { return true }
        let alert = NSAlert()
        alert.messageText = tr("放弃未保存的更改？", "Discard unsaved changes?")
        alert.informativeText = tr("关闭后当前工程的更改会丢失。", "Changes to this project will be lost.")
        alert.addButton(withTitle: tr("取消", "Cancel"))
        alert.addButton(withTitle: tr("放弃更改", "Discard Changes")).hasDestructiveAction = true
        guard alert.runModal() == .alertSecondButtonReturn else { return false }
        window.isDocumentEdited = false
        return true
    }

    func application(_ sender: NSApplication, openFiles filenames: [String]) {
        guard filenames.count == 1, let path = filenames.first,
              URL(fileURLWithPath: path).pathExtension.lowercased() == "emcraft" else {
            sender.reply(toOpenOrPrint: .failure)
            return
        }
        pendingFile = URL(fileURLWithPath: path)
        openPendingFile()
        sender.reply(toOpenOrPrint: .success)
    }

    private func openPendingFile() {
        guard ready, let file = pendingFile else { return }
        pendingFile = nil
        window.makeKeyAndOrderFront(nil)
        do {
            let text = try readText(file)
            send("window.emcraftOpen(text, name)", ["text": text, "name": file.lastPathComponent])
        } catch {
            showError(error.localizedDescription)
        }
    }

    private func showError(_ message: String) {
        #if WORKBENCH_TEST
        fputs("Desktop: \(message)\n", stderr)
        exit(1)
        #else
        let alert = NSAlert()
        alert.messageText = "EMCraft"
        alert.informativeText = message
        alert.addButton(withTitle: tr("确定", "OK"))
        alert.runModal()
        #endif
    }

    private func isLocal(_ url: URL?) -> Bool {
        guard let url, url.isFileURL else { return false }
        return url.standardizedFileURL.path == index.standardizedFileURL.path
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        decisionHandler(action.targetFrame?.isMainFrame == true && isLocal(action.request.url)
                        && !ready ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        ready = true
        openPendingFile()
        #if WORKBENCH_TEST
        verifyWorkbench(web)
        #endif
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
                 withError error: Error) {
        if !ready { showError(error.localizedDescription) }
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        ready = false
        active?.cancel()
        // Do not deliver the old page's replies to the reloaded workbench,
        // whose request IDs start again at zero.
        reloadPending = true
        showError(tr("界面进程已退出，未保存的修改可能丢失。请重新打开工程。", "The workbench closed unexpectedly. Unsaved changes may be lost. Please reopen your project."))
        window.isDocumentEdited = false
        reloadIfIdle()
    }

    private func reloadIfIdle() {
        guard reloadPending, active == nil, !quitPending else { return }
        reloadPending = false
        web.loadFileURL(index, allowingReadAccessTo: index.deletingLastPathComponent())
    }

    // Call only fixed JS functions. User files, names and diagnostics are values,
    // never interpolated into executable JavaScript.
    private func send(_ code: String, _ arguments: [String: Any]) {
        web.callAsyncJavaScript(code, arguments: arguments, in: nil, in: .page) { result in
            if case .failure(let error) = result {
                self.showError(tr("工作台未能处理请求。\n\(error.localizedDescription)", "The workbench could not process the request.\n\(error.localizedDescription)"))
            }
        }
    }

    private func reply(_ id: String, _ text: String, ok: Bool = true,
                       cancelled: Bool = false, name: String = "") {
        let response: [String: Any] = ["id": id, "ok": ok, "text": text,
                                      "cancelled": cancelled, "name": name]
        send("window.emcraftReceive(response)", ["response": response])
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, isLocal(message.frameInfo.request.url),
              let data = message.body as? [String: Any],
              let action = data["action"] as? String else { return }
        if action == "appearance" {
            let previous = WorkbenchAppearance.current
            guard let json = data["text"] as? String,
                  let value = WorkbenchAppearance.save(json) else { return }
            if value.language != previous.language { makeMenu() }
            value.apply(to: controller)
            return
        }
        if action == "dirty" {
            if let dirty = data["value"] as? Bool { window.isDocumentEdited = dirty }
            return
        }
        guard let id = data["id"] as? String else { return }
        let text = data["text"] as? String ?? ""
        guard !quitPending else { return }
        switch action {
        case "cancel":
            if let active, Solver.simulations.contains(active.action) { active.cancel() }
            reply(id, "")
        case "pcbExample":
            guard let file = Bundle.main.url(forResource: "guarded-patch-report", withExtension: "json") else {
                return reply(id, tr("未找到贴片示例结果。", "The patch example results could not be found."), ok: false)
            }
            do {
                let value = try readText(file, maxBytes: 64 * 1024 * 1024)
                exampleReport = value
                reply(id, value)
            }
            catch { reply(id, error.localizedDescription, ok: false) }
        case _ where Solver.simulations.contains(action), "tune", "validate", "replane":
            startJob(id: id, action: action, text: text)
        case "deembed", "fixture", "assess":
            guard active == nil, !showingPanel else { return reply(id, tr("请先结束当前操作。", "Finish the current action first."), ok: false) }
            if action == "fixture" {
                selectInput(id, tr("选择双端口夹具，端口 1 接仪器，端口 2 接被测板", "Select a two-port fixture with port 1 on the instrument and port 2 on the board"), ["s2p"]) { fixture in
                    self.selectInput(id, tr("选择含夹具的单端口测量", "Choose a one-port measurement with the fixture"), ["s1p"]) { trace in
                        self.startJob(id: id, action: action, text: text, measurement: trace, fixture: fixture)
                    }
                }
            } else {
                let assess = action == "assess"
                selectInput(id, assess ? tr("选择板端对照数据", "Choose board-plane reference data") : tr("选择 VNA 测得的单端口 Touchstone 文件", "Choose the one-port Touchstone file measured by the VNA"),
                            assess ? ["s1p", "json"] : ["s1p"]) { url in
                    self.startJob(id: id, action: action, text: text, measurement: url)
                }
            }
        case "open", "save", "export":
            guard !showingPanel else { return reply(id, tr("已有文件对话框打开。", "A file dialog is already open."), ok: false) }
            let name = data["name"] as? String ?? "EMCraft"
            chooseFile(id: id, action: action, name: name, text: text)
        default:
            reply(id, tr("未知操作。", "Unknown action."), ok: false)
        }
    }

    private func selectInput(_ id: String, _ title: String, _ extensions: [String],
                             _ selected: @escaping (URL) -> Void) {
        let panel = NSOpenPanel()
        panel.title = title
        panel.allowedContentTypes = extensions.map { UTType(filenameExtension: $0) ?? .data }
        panel.allowsMultipleSelection = false
        showingPanel = true
        localizePanel(panel)
        panel.beginSheetModal(for: window) { response in
            self.showingPanel = false
            guard response == .OK, let url = panel.url else {
                return self.reply(id, "", ok: false, cancelled: true)
            }
            selected(url)
        }
    }

    private func startJob(id: String, action: String, text: String,
                          measurement: URL? = nil, fixture: URL? = nil) {
        guard active == nil else { return reply(id, tr("请等待上一次求解完成。", "Wait for the previous simulation to finish."), ok: false) }
        let job = SolverJob(action: action)
        active = job
        let tool = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/emcraft")
        let stop = job.stop
        let cached = boardReport
        let example = exampleReport
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result {
                if action == "replane" {
                    for report in [cached, example].compactMap({ $0 }) {
                        let reply = try Solver.run(action, project: text, executable: tool,
                            stop: stop, boardReport: report) { _, _, _, _, _ in }
                        if reply.trimmingCharacters(in: .whitespacesAndNewlines) != "null" {
                            return reply
                        }
                    }
                    return "null"
                }
                return try Solver.run(action, project: text, executable: tool, stop: stop,
                                      measurement: measurement, fixture: fixture) { done, total, pass, passes, retry in
                    DispatchQueue.main.async {
                        guard self.active === job, !job.cancelled else { return }
                        let fraction = (Double(pass - 1) + Double(done) / Double(total)) / Double(passes)
                        // Combined progress is normalized across two sweeps.
                        // It does not count physical FDTD time steps.
                        let message: String
                        switch action {
                        case "adaptive":
                            message = (retry ? tr("完整时窗复核功率", "Checking power over the full time window") : tr("计算全频段响应与目标频点场", "Computing sweep and target fields")) + tr("  \(done) / \(total) 步", "  Step \(done) / \(total)")
                        case "converge":
                            message = tr("网格收敛检查  \(fraction < 0.5 ? "较粗网格" : "较细网格")  \(Int(fraction * 100))%", "Mesh convergence  ·  \(fraction < 0.5 ? "coarser mesh" : "finer mesh")  \(Int(fraction * 100))%")
                        case "fields", "settle-fields":
                            message = tr("电磁场分析  \(done) / \(total) 步", "Field analysis  ·  Step \(done) / \(total)")
                        case "settle":
                            message = tr("延长时窗  \(done) / \(total) 步", "Extended window  ·  Step \(done) / \(total)")
                        default:
                            message = tr("正在求解  \(done) / \(total) 步", "Solving  ·  Step \(done) / \(total)")
                        }
                        let event: [String: Any] = ["fraction": fraction, "message": message,
                                                    "pass": pass, "passes": passes]
                        self.send("window.emcraftProgress(event)", ["event": event])
                    }
                }
            }
            DispatchQueue.main.async {
                guard self.active === job else { return }
                self.active = nil
                if self.quitPending { NSApp.reply(toApplicationShouldTerminate: true); return }
                if self.reloadPending { self.reloadIfIdle(); return }
                if job.cancelled { return self.reply(id, "", ok: false, cancelled: true) }
                switch result {
                case .success(let value):
                    if let source = measurement, action != "assess" {
                        return self.saveMeasurement(id: id, source: source, text: value, fixture: fixture)
                    }
                    if Solver.simulations.contains(action) && value.contains("\"solver\":\"yee-fdtd-metal-cpml\"") {
                        self.boardReport = value
                    }
                    self.reply(id, value)
                case .failure(let error): self.reply(id, error.localizedDescription, ok: false)
                }
            }
        }
    }

    private func saveMeasurement(id: String, source: URL, text: String, fixture: URL?) {
        let panel = NSSavePanel()
        panel.title = tr("另存去嵌后的单端口数据", "Save De-embedded One-Port Data")
        panel.allowedContentTypes = [UTType(filenameExtension: "s1p") ?? .data]
        panel.nameFieldStringValue = source.deletingPathExtension().lastPathComponent + "-deembedded.s1p"
        panel.isExtensionHidden = false
        showingPanel = true
        localizePanel(panel)
        panel.beginSheetModal(for: window) { response in
            self.showingPanel = false
            guard response == .OK, let url = panel.url else {
                return self.reply(id, "", ok: false, cancelled: true)
            }
            do {
                try saveTrace(text, source: source, destination: url, fixture: fixture)
                self.reply(id, tr("沿用原文件参考阻抗", "Original reference impedance retained"), name: url.lastPathComponent)
            } catch {
                self.reply(id, error.localizedDescription, ok: false)
            }
        }
    }

    private func chooseFile(id: String, action: String, name: String, text: String) {
        let panel: NSSavePanel
        if action == "open" {
            let open = NSOpenPanel()
            open.allowedContentTypes = [project, .json]
            open.allowsMultipleSelection = false
            open.title = tr("打开工程", "Open Project")
            panel = open
        } else {
            panel = NSSavePanel()
            let exporting = action == "export"
            let ext = exporting ? "s1p" : "emcraft"
            let type = exporting ? UTType(filenameExtension: ext) : project
            if let type { panel.allowedContentTypes = [type] }
            panel.title = exporting ? tr("导出 Touchstone", "Export Touchstone") : tr("保存工程", "Save Project")
            let filename = (name as NSString).lastPathComponent
            let suffix = (filename as NSString).pathExtension.lowercased()
            let base = ["emcraft", "s1p"].contains(suffix) ?
                (filename as NSString).deletingPathExtension : filename
            panel.nameFieldStringValue = (base.isEmpty ? "EMCraft" : base) + "." + ext
            panel.isExtensionHidden = false
        }
        showingPanel = true
        localizePanel(panel)
        panel.beginSheetModal(for: window) { response in
            self.showingPanel = false
            guard response == .OK, let url = panel.url else {
                return self.reply(id, "", ok: false, cancelled: true)
            }
            do {
                if action == "open" {
                    self.reply(id, try readText(url), name: url.lastPathComponent)
                } else {
                    try text.write(to: url, atomically: true, encoding: .utf8)
                    self.reply(id, text, name: url.lastPathComponent)
                }
            } catch {
                self.reply(id, error.localizedDescription, ok: false)
            }
        }
    }

    private func makeMenu() {
        let tr = WorkbenchAppearance.current.label
        let bar = NSMenu()
        func submenu(_ title: String) -> NSMenu {
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            bar.addItem(item)
            let menu = NSMenu(title: title)
            item.submenu = menu
            return menu
        }
        let app = submenu("EMCraft")
        app.addItem(withTitle: tr("关于 EMCraft", "About EMCraft"), action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        app.addItem(withTitle: tr("检查更新…", "Check for Updates…"), action: #selector(checkUpdates), keyEquivalent: "").target = self
        app.addItem(.separator())
        app.addItem(withTitle: tr("外观与语言…", "Appearance & Language…"),
                    action: #selector(openAppearance), keyEquivalent: ",").target = self
        app.addItem(.separator())
        app.addItem(withTitle: tr("隐藏 EMCraft", "Hide EMCraft"), action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        app.addItem(withTitle: tr("退出 EMCraft", "Quit EMCraft"), action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let file = submenu(tr("文件", "File"))
        for (title, key, action) in [(tr("新建工程", "New Project"), "n", "new"), (tr("打开工程…", "Open Project…"), "o", "open"),
                                     (tr("保存工程…", "Save Project…"), "s", "save"), (tr("导出 Touchstone…", "Export Touchstone…"), "e", "export"),
                                     (tr("运行仿真", "Run Simulation"), "r", "solve")] {
            let item = file.addItem(withTitle: title, action: #selector(command(_:)), keyEquivalent: key)
            item.representedObject = action
            item.target = self
        }
        file.addItem(.separator())
        file.addItem(withTitle: tr("关闭窗口", "Close Window"), action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        let edit = submenu(tr("编辑", "Edit"))
        for (title, key, selector) in [(tr("撤销", "Undo"), "z", "undo:"), (tr("重做", "Redo"), "Z", "redo:"),
                                        (tr("剪切", "Cut"), "x", "cut:"), (tr("复制", "Copy"), "c", "copy:"),
                                        (tr("粘贴", "Paste"), "v", "paste:"), (tr("全选", "Select All"), "a", "selectAll:")] {
            edit.addItem(withTitle: title, action: NSSelectorFromString(selector), keyEquivalent: key)
        }
        let windows = submenu(tr("窗口", "Window"))
        windows.addItem(withTitle: tr("最小化", "Minimize"), action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windows.addItem(withTitle: tr("缩放", "Zoom"), action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        NSApp.windowsMenu = windows
        NSApp.mainMenu = bar
    }

    @objc private func openAppearance() {
        guard ready, !showingPanel, window.attachedSheet == nil else { return }
        send("window.openCraftAppearance()", [:])
    }

    private var updater: Process?

    @objc private func checkUpdates() {
        if let running = updater, running.isRunning {
            NSRunningApplication(processIdentifier: running.processIdentifier)?.activate(options: [])
            return
        }
        // Never launch a command from PATH, the workspace or a linked file.
        let helper = Bundle.main.bundleURL.resolvingSymlinksInPath()
            .appendingPathComponent("Contents/MacOS/craft-updater-gui")
        let process = Process()
        process.executableURL = helper
        process.arguments = ["--product", "emcraft"]
        let appearance = WorkbenchAppearance.current
        var environment = ProcessInfo.processInfo.environment
        environment["CRAFT_UI_THEME"] = appearance.theme.rawValue
        environment["CRAFT_UI_LANGUAGE"] = appearance.language.rawValue
        process.environment = environment
        do {
            guard helper.resolvingSymlinksInPath() == helper else { throw CocoaError(.fileReadInvalidFileName) }
            try process.run()
            updater = process
        } catch {
            let alert = NSAlert()
            alert.messageText = tr("缺少更新工具", "Updater Unavailable")
            alert.informativeText = tr("此版本未包含可用的更新工具，请使用完整的套件预览包。", "This build does not include a working updater. Use the full suite preview package.")
            alert.addButton(withTitle: tr("确定", "OK"))
            alert.beginSheetModal(for: window)
        }
    }

    @objc private func command(_ item: NSMenuItem) {
        guard ready, !showingPanel, let action = item.representedObject as? String else { return }
        send("window.emcraftCommand(action)", ["action": action])
    }

    private func dialog(_ message: String) -> NSAlert {
        let alert = NSAlert()
        alert.messageText = "EMCraft"
        alert.informativeText = message
        alert.addButton(withTitle: tr("确定", "OK"))
        return alert
    }

    func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
                 initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping () -> Void) {
        dialog(message).beginSheetModal(for: window) { _ in completionHandler() }
    }

    func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
                 initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (Bool) -> Void) {
        let alert = dialog(message)
        alert.addButton(withTitle: tr("取消", "Cancel"))
        alert.beginSheetModal(for: window) { completionHandler($0 == .alertFirstButtonReturn) }
    }

    func webView(_ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String,
                 defaultText: String?, initiatedByFrame frame: WKFrameInfo,
                 completionHandler: @escaping (String?) -> Void) {
        let alert = dialog(prompt)
        let field = NSTextField(string: defaultText ?? "")
        field.frame = NSRect(x: 0, y: 0, width: 300, height: 24)
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.addButton(withTitle: tr("取消", "Cancel"))
        alert.beginSheetModal(for: window) { response in
            completionHandler(response == .alertFirstButtonReturn ? field.stringValue : nil)
        }
    }
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    let delegate = Desktop()
    app.delegate = delegate
    #if WORKBENCH_TEST
    app.setActivationPolicy(.accessory)
    #else
    app.setActivationPolicy(.regular)
    #endif
    withExtendedLifetime(delegate) { app.run() }
}
