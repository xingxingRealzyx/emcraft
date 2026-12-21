// Compiled into a private, temporary copy of the bundle by tests/macos.sh.
import AppKit
import WebKit

// Run in two fresh app processes. Only the isolated defaults suite is shared.
@MainActor
private func verifyAppearance(_ web: WKWebView) async throws {
    let seed = ProcessInfo.processInfo.environment["CRAFT_APPEARANCE_SEED"] == "1"
    let dark = WorkbenchAppearance(theme: .dark, language: .en)
    let expected = seed ? WorkbenchAppearance() : dark
    let helper = """
        const get = id => document.getElementById(id);
        const choice = (key, value) => document.querySelector('[data-appearance-'+key+'="'+value+'"]');
        const check = (theme, lang) => {
            const root = document.documentElement;
            const resolved = theme === 'system' ? (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light') : theme;
            if (root.dataset.theme !== resolved || root.lang !== (lang === 'en' ? 'en' : 'zh-CN') ||
                window.craftPreferences.theme !== theme || window.craftPreferences.language !== lang ||
                choice('language', lang).getAttribute('aria-pressed') !== 'true' ||
                choice('theme', theme).getAttribute('aria-pressed') !== 'true') {
                throw Error('Expected '+theme+'/'+lang+', got '+JSON.stringify(window.craftPreferences)+' '+root.dataset.theme+' '+root.lang);
            }
        };
        const wait = async test => {
            for (let i=0; i<600; ++i) {
                if (test()) return;
                await new Promise(ok => setTimeout(ok, 25));
            }
            throw Error('Appearance setup timed out');
        };
    """
    func run(_ code: String) async throws {
        _ = try await web.callAsyncJavaScript(helper + code, arguments: [:], in: nil, contentWorld: .page)
    }
    func menu() -> NSMenuItem? {
        NSApp.mainMenu?.items.first?.submenu?.items.first { $0.keyEquivalent == "," }
    }
    try await run("""
        await wait(() => !!window.openCraftAppearance && !get('length_mm').disabled && get('cover').hidden);
        check('\(expected.theme.rawValue)', '\(expected.language.rawValue)');
    """)
    guard WorkbenchAppearance.current == expected,
          NSApp.appearance?.name == (seed ? nil : .darkAqua),
          let item = menu(), item.title == expected.label("外观与语言…", "Appearance & Language…"),
          item.keyEquivalentModifierMask == .command, let action = item.action,
          NSApp.sendAction(action, to: item.target, from: item) else { throw HostError("Startup or Cmd+, failed") }
    try await run("""
        await wait(() => get('appearanceDialog').open);
        if (window.craftPreferences.theme === 'system') {
            choice('theme', 'dark').click();
            choice('language', 'en').click();
        }
        check('dark', 'en');
        if (get('appearanceTitle').textContent !== 'Appearance & Language') throw Error('English dialog');
        const fresh = document.querySelector('[data-command="new"]');
        if (!fresh.textContent.includes('New')) throw Error('English command');
        window.webkit.messageHandlers.emcraft.postMessage({action: 'appearance', text: '{"theme":"invalid","language":"zh"}'});
    """)
    guard WorkbenchAppearance.current == dark, NSApp.appearance?.name == .darkAqua,
          menu()?.title == "Appearance & Language…",
          NSApp.mainMenu?.item(withTitle: "File") != nil, web.window?.isDocumentEdited == false else {
        throw HostError("Dark appearance or English menu failed")
    }
    do {
        _ = try readText(Bundle.main.bundleURL)
        throw HostError("Accepted a directory as a project")
    } catch let error as HostError where error.errorDescription == "Select a regular file." {}
    // The temporary app includes a recording stub, never the release updater.
    if let marker = ProcessInfo.processInfo.environment["CRAFT_TEST_UPDATER"] {
        guard let update = NSApp.mainMenu?.items.first?.submenu?.item(at: 1),
              update.title == "Check for Updates…", let action = update.action,
              NSApp.sendAction(action, to: update.target, from: update) else {
            throw HostError("Missing updater menu action")
        }
        let request = "--product emcraft dark en\n"
        for _ in 0..<100 {
            if (try? String(contentsOfFile: marker, encoding: .utf8)) == request { break }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        guard try String(contentsOfFile: marker, encoding: .utf8) == request else {
            throw HostError("Updater did not inherit workbench preferences")
        }
        try FileManager.default.removeItem(atPath: marker)
    }
    if seed {
        if ProcessInfo.processInfo.environment["EMCRAFT_APPEARANCE_SCREENSHOT"] != nil {
            // Let scheduled canvas repaints reach the capture surface.
            try await Task.sleep(nanoseconds: 500_000_000)
            try await snapshot(web, "EMCRAFT_APPEARANCE_SCREENSHOT")
        }
        exit(WorkbenchAppearance.defaults.synchronize() ? 0 : 1)
    }
    try await run("""
        get('appearanceClose').click();
        get('appearanceOpen').click();
        if (!get('appearanceDialog').open) throw Error('Toolbar');
        choice('theme', 'light').click();
        choice('language', 'zh').click();
        check('light', 'zh');
        if (!document.querySelector('[data-command="new"]').textContent.includes('新建')) throw Error('Chinese command');
    """)
    guard NSApp.appearance?.name == .aqua, menu()?.title == "外观与语言…" else {
        throw HostError("Light appearance or Chinese menu failed")
    }
    try await run("""
        choice('theme', 'system').click();
        await wait(() => document.documentElement.dataset.theme === (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'));
        check('system', 'zh');
        get('appearanceClose').click();
    """)
    guard WorkbenchAppearance.current == WorkbenchAppearance(), NSApp.appearance == nil,
          NSApp.mainMenu?.item(withTitle: "文件") != nil, web.window?.isDocumentEdited == false else {
        throw HostError("System appearance failed")
    }
    print("Desktop · native menu, themes, languages and relaunch passed")
}

@MainActor
func verifyWorkbench(_ web: WKWebView) {
    let update = NSApp.mainMenu?.items.first?.submenu?.item(at: 1)
    precondition(update?.title == tr("检查更新…", "Check for Updates…") && update?.target is Desktop)
    precondition(update?.action == NSSelectorFromString("checkUpdates"))
    Task { @MainActor in
        do {
            try await verifyAppearance(web)
            try await Task.detached { try verifyMeasurement() }.value
            let wait = """
                const get = id => document.getElementById(id);
                const wait = async () => {
                  for (let i=0; i<800; ++i) {
                    if (!get("length_mm").disabled && get("cover").hidden) return;
                    await new Promise(ok=>setTimeout(ok, 25));
                  }
                  throw Error("No response: "+get("state").textContent);
                };
                await wait();
            """
            let check = wait + """
                if (get("export").disabled || !get("s11").textContent.includes("13.37")) {
                  throw Error("Incorrect initial calculation");
                }
                await new Promise(ok=>setTimeout(ok,200));
                for (const id of ["curve","pattern"]) {
                  let c = get(id);
                  const data = c.getContext('2d').getImageData(0,0,c.width,c.height).data;
                  let drawn=0;
                  for (let i=0;i<data.length;i+=4) if (data[i+3] && data[i+2]<180) drawn++;
                  if (drawn<1200) throw Error("No graphics on "+id);
                }
                return get("impedance").textContent;
            """
            let impedance = try await web.callAsyncJavaScript(check, arguments: [:], in: nil, contentWorld: .page)
            print("Desktop readout", impedance ?? "-")
            try await snapshot(web, "EMCRAFT_SCREENSHOT")
            let actions = wait + """
                get('curve').dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowRight'}));
                if (!get('badge').textContent.includes('2455')) throw Error('marker');
                document.querySelector('[data-command=tune]').click();
                await wait();
                if (Math.abs(get('length_mm').valueAsNumber - 57.69636)>.0001) throw Error('length');
                get('undo').click();
                await wait();
                if (get('length_mm').valueAsNumber !== 58.4) throw Error('undo');
                get('radius_mm').value = 1;
                get('radius_mm').dispatchEvent(new Event('input'));
                if (!get('export').disabled || get('cover').hidden) throw Error('stale results');
                document.querySelector('[data-command=solve]').click();
                for(let i=0; i<200 && get('length_mm').disabled; i++)
                  await new Promise(ok=>setTimeout(ok,25));
                if(!get('state').textContent.includes('96') || !get('export').disabled) throw Error('validation');
                get('radius_mm').value = 0.25;
                get('radius_mm').dispatchEvent(new Event('input'));
                await wait();
                return 'marker, tune, undo, stale and invalid inputs passed';
            """
            print(try await web.callAsyncJavaScript(actions, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            struct Example: Decodable {
                struct Target: Decodable { let s11_db: Double }
                struct Diagnostic: Decodable {
                    let refined_lines, refinement_passes, slot_edges, reopened_gaps, compensated_edges, unresolved_gaps: Int
                    var cells: [String: Int] {
                        ["refined_lines": refined_lines, "refinement_passes": refinement_passes,
                         "slot_edges": slot_edges, "reopened_gaps": reopened_gaps, "compensated_edges": compensated_edges,
                         "unresolved_gaps": unresolved_gaps]
                    }
                }
                struct Comparison: Decodable {
                    let spatial_ok: Bool, temporal_ok: Bool
                    let coarse_discretization: Diagnostic
                }
                struct Run: Decodable {
                    struct Pass: Decodable { let pass: Int }
                    let passes: [Pass]
                }
                let adaptive: Run?
                let discretization: Diagnostic
                let target: Target, convergence: Comparison
                let tail_db: Double, converged: Bool
            }
            let url = Bundle.main.url(forResource: "guarded-patch-report", withExtension: "json")!
            let example = try JSONDecoder().decode(Example.self, from: Data(contentsOf: url))
            precondition(example.converged == (example.tail_db < -40))
            let exportBlocked = example.converged ? "false" : "true"
            let expectedDB = String(format: "%.2f", locale: Locale(identifier: "en_US_POSIX"), abs(example.target.s11_db))
            let pcb = wait + """
                get('switch-pcb').click();
                await wait();
                if (get('switch-pcb').getAttribute('aria-pressed') !== 'true' ||
                    get('pending-pcb').hidden === false || !get('measured').hidden ||
                    !get('m-value').textContent.includes('Ω') ||
                    !get('sim').textContent.includes('dB') ||
                    !get('sim').textContent.includes('\(expectedDB)') ||
                    !get('mae-value').textContent.includes('dB') ||
                    !get('detail').textContent.includes('81') ||
                    get('export').disabled!==\(exportBlocked)) {
                    throw Error('Incorrect patch example: '+get('state').textContent);
                }
                get('zoom-full').click();
                if (get('zoom-full').getAttribute('aria-pressed')!=='true') throw Error('full view');
                get('zoom-top').click();
                await new Promise(ok=>setTimeout(ok,200));
                const c=get('board');
                const pixels=c.getContext('2d').getImageData(0,0,c.width,c.height).data;
                let warm=0;
                for (let i=0;i<pixels.length;i+=4) {
                  if (pixels[i]>220 && pixels[i+1]>125 && pixels[i+2]<140) ++warm;
                }
                if (warm<1000) throw Error('PCB copper missing');
                return [get('sim'),get('m-value'),get('mae-value')].map(e=>e.textContent).join(', ');
            """
            let readout = try await web.callAsyncJavaScript(pcb, arguments: [:], in: nil, contentWorld: .page)
            print("PCB simulated, impedance, minimum", readout ?? "-")
            try await snapshot(web, "EMCRAFT_PCB_SCREENSHOT")

            let precision = wait + """
                get("precision-open").click();
                if(!get("precision").open||get("precision-form").hidden) throw Error("No precision form");
                const passes=get("precision-form").elements.passes;
                passes.value="9";
                passes.dispatchEvent(new Event("input",{bubbles:true}));
                get("precision-apply").click();
                if(!get("precision-error").textContent||!get("precision").open) throw Error("Invalid pass limit accepted");
                get("precision-cancel").click();
                get("precision-open").click();
                if(passes.value==="9") throw Error("Cancelled control changed project");
                await new Promise(ok=>setTimeout(ok,200));
                return get("precision-hint").textContent;
            """
            print(try await web.callAsyncJavaScript(precision, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            try await snapshot(web, "EMCRAFT_PRECISION_SCREENSHOT")
            let precisionTabs = ["reference", "port", "iterations", "results"]
            for tab in precisionTabs {
                let controls = wait + """
                    get("precision-"+tab).click();
                    if(tab==="reference"&&get("fixture").disabled) throw Error("Fixture disabled");
                    if(tab==="results"&&(get("acceptance-rows").rows.length!==7||get("assess").disabled))
                      throw Error("Missing checks");
                    if(tab==="port"&&(!get("rf-values").textContent||!get("conformal-values").textContent))
                      throw Error("Missing port diagnostics");
                    if(tab==="iterations"&&get("iteration-rows").rows.length!==expected)
                      throw Error("Incorrect iteration table");
                    await new Promise(ok=>setTimeout(ok,200));
                    return get("precision-"+tab).textContent;
                """
                print(try await web.callAsyncJavaScript(controls, arguments: [
                    "tab":tab, "expected":example.adaptive?.passes.count ?? 0
                ], in: nil, contentWorld: .page) ?? "-")
                try await snapshot(web, "EMCRAFT_"+tab.uppercased()+"_SCREENSHOT")
            }
            _ = try await web.callAsyncJavaScript("document.getElementById('precision-close').click()", arguments: [:], in: nil, contentWorld: .page)

            let far = wait + """
                if(get("view-far").disabled || get("view-near").disabled || !get("pcb-pattern").hidden)
                    throw Error("Expected a cached field solution and an initial board view");
                get("view-far").click();
                for(const value of ["realized_gain_dbi","gain_dbi","directivity_dbi"]) {
                    get("far-metric").value=value;
                    get("far-metric").dispatchEvent(new Event("change"));
                }
                await new Promise(ok=>setTimeout(ok,300));
                const required=["far-directivity","far-gain","far-realized"];
                if(get("pcb-pattern").hidden || get("field-values").hidden ||
                    required.some(id=>!get(id).textContent.includes("dBi")) ||
                    !get("far-efficiency").textContent.includes("%") ||
                    !get("field-frequency").textContent.includes("8000") ||
                    !get("field-status").classList.contains("warn") ||
                    get("near-plane").options.length!==4)
                    throw Error("Incorrect field readings or missing mesh warning");
                return required.map(id=>get(id).textContent).join(", ");
            """
            print(try await web.callAsyncJavaScript(far, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            try await snapshot(web, "EMCRAFT_FAR_SCREENSHOT")
            let near = wait + """
                get('view-near').click();
                for(const k of ["e_v_m","h_a_m","j_a_m"]) {
                    get("near-kind").value=k;
                    get("near-kind").dispatchEvent(new Event("change"));
                    for(const n of [1,2,3,0]) {
                        get("near-plane").selectedIndex=n;
                        get("near-plane").dispatchEvent(new Event("change"));
                        const c=get("near-field");
                        c.dispatchEvent(new KeyboardEvent("keydown",{key:"ArrowDown"}));
                        if (c.hidden || !get("near-peak").textContent.includes(k==="e_v_m"?"V/m":"A/m") ||
                            !get("near-xy").textContent.includes("mm")) throw Error("Probe failed: "+k+n);
                    }
                }
                await new Promise(ok=>setTimeout(ok,200));
                return get("near-peak").textContent;
            """
            print(try await web.callAsyncJavaScript(near, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            try await snapshot(web, "EMCRAFT_SURFACE_SCREENSHOT")
            _ = try await web.callAsyncJavaScript(wait + "get('view-board').click(); return true;", arguments: [:], in: nil, contentWorld: .page)
            let coax = wait + """
                get("coax-open").click();
                if (!get("coax").open) throw Error('Missing coax editor');
                get("coax-tem").click();
                const mm=get("coax").querySelector("[name=deembed_mm]");
                mm.value=40;
                mm.dispatchEvent(new Event("input",{bubbles:true}));
                if (!get("coax-remaining").textContent.includes("60 mm")) throw Error("Retained length");
                await new Promise(ok=>setTimeout(ok,150));
                return "Coax editor opened";
            """
            print(try await web.callAsyncJavaScript(coax, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            try await snapshot(web, "EMCRAFT_COAX_SCREENSHOT")
            let dialog = wait + """
                const apply = async id => {
                  get(id+"-apply").click();
                  for (let i=0; i<240 && get(id).open; ++i) {
                    if (get(id+"-error").textContent) throw Error(get(id+"-error").textContent);
                    await new Promise(ok=>setTimeout(ok,25));
                  }
                  if (get(id).open) throw Error("No reply for "+id);
                  await wait();
                };
            """
            let planes = dialog + """
                await apply("coax");
                if (get("feed-values").hidden || get("view-feed").disabled || !get("measured").hidden ||
                    get("view-mesh").disabled || !get("selected-label").textContent.includes("40 mm"))
                  throw Error("Reference plane or coarse grid unavailable: "+get("state").textContent);
                const db=id=>Number(get("feed-"+id).textContent.match(/[0-9]+[.][0-9]+/)[0]);
                const base=db("board");
                if (base!==\(expectedDB)||Math.abs(db("connector")-base-0.20)>0.02||
                    Math.abs(db("selected")-base-0.12)>0.02||
                    ["board","connector","selected"].some(id=>!get("feed-"+id).textContent.includes("°")))
                  throw Error("Reference-plane loss or phase mismatch");
                await new Promise(ok=>setTimeout(ok,150));
                return "Cached reference planes and phase readouts passed";
            """
            print(try await web.callAsyncJavaScript(planes, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            try await snapshot(web, "EMCRAFT_FEED_SCREENSHOT")
            let restore = dialog + """
                get("coax-open").click();
                get("coax").querySelector("[name=deembed_mm]").value=100;
                await apply("coax");
                if(get("feed-board").textContent!==get("feed-selected").textContent)
                    throw Error("Full de-embedding did not recover board");
                get("coax-open").click();
                get("coax-direct").click();
                await apply("coax");
                if(!get("view-feed").hidden || !get("measured").hidden || get("view-mesh").disabled)
                    throw Error("Original result not restored");
                get("components-open").click();
                get("add-component").click();
                const row=get("component-list").firstElementChild;
                for (const [key,value] of Object.entries({name:"J1",ax:13.5,ay:8,bx:15,by:8})) {
                  const input=row.querySelector("[name="+key+"]");
                  input.value=value;
                  input.dispatchEvent(new Event("input",{bubbles:true}));
                }
                await new Promise(ok=>setTimeout(ok,150));
                return "Original board and complete de-embedding passed";
            """
            print(try await web.callAsyncJavaScript(restore, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            try await snapshot(web, "EMCRAFT_COMPONENTS_SCREENSHOT")
            let assembly = dialog + """
                await apply("components");
                if (!get("export").disabled || !get("view-mesh").disabled ||
                    !get("components-open").textContent.includes("1")) throw Error("Stale bare-board results");
                get("components-open").click();
                get("component-list").firstElementChild.querySelector("button").click();
                await apply("components");
                if (get("view-mesh").disabled || !get("measured").hidden)
                    throw Error("Board not restored after removing jumper");
                return "Assembly change invalidates cached spectra";
            """
            print(try await web.callAsyncJavaScript(assembly, arguments: [:], in: nil, contentWorld: .page) ?? "-")

            let stack = wait + """
                if (!get("layer-count").textContent.includes("4 层") ||
                    get("copper-layer").options.length !== 5 || get("converge").disabled ||
                    get("port-mode").value !== "width" || get("port_width_mm").valueAsNumber !== 0.8)
                  throw Error("Four-layer model or distributed port missing");
                get("stack-open").click();
                if (!get("stack").open || get("layer-rows").rows.length !== 4)
                  throw Error("Copper stack missing");
                get("add-dielectric").click();
                get("add-pec").click();
                const boxes=get("environments").children;
                if (boxes.length !== 2 || boxes[0].querySelector("[name=er]").disabled ||
                    !boxes[1].querySelector("[name=er]").disabled)
                  throw Error("Environment material editor");
                await new Promise(ok=>setTimeout(ok,200));
                return "Four copper layers, port and environment controls passed";
            """
            print(try await web.callAsyncJavaScript(stack, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            try await snapshot(web, "EMCRAFT_STACK_SCREENSHOT")
            let materials = wait + """
                get("stack-cancel").click();
                get("stack-open").click();
                get("stack-materials").click();
                for(const t of [0.25,0.5,0.25]){
                    get("add-lamina").click();
                    const editor=get("laminates").lastElementChild.querySelector("[name=thickness_mm]");
                    editor.value=t;
                    editor.dispatchEvent(new Event("input",{bubbles:true}));
                }
                for(const key of ["copper","top_mask","bottom_mask"]) get("use-"+key).click();
                if(get("laminates").children.length!==3||get("laminate-total").classList.contains("warn"))
                    throw Error("Layer editor total");
                await new Promise(ok=>setTimeout(ok,200));
                return "Laminate, foil and mask editors passed";
            """
            print(try await web.callAsyncJavaScript(materials, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            try await snapshot(web, "EMCRAFT_MATERIALS_SCREENSHOT")
            let mesh = wait + """
                get("stack-cancel").click();
                get("stack-open").click();
                if (get("environments").childElementCount || get("laminates").childElementCount || get("use-copper").checked) throw Error("Cancelled edits persisted");
                get("layer-rows").rows[2].querySelector("button").click();
                if (get("stack").open || get("copper-layer").value !== "2")
                  throw Error("Layer selection failed");
                get("copper-layer").value="all";
                get("copper-layer").dispatchEvent(new Event("change"));
                if (get("view-mesh").disabled) throw Error("Missing coarse sweep");
                get("view-mesh").click();
                if (get("mesh-values").hidden || !get("point-values").hidden ||
                    !get("mesh-summary").textContent || !get("temporal").textContent ||
                    !get("mesh-shift").textContent.includes("MHz") ||
                    !get("mesh-max").textContent.includes("dB") ||
                    !get("mesh-mae").textContent.includes("dB"))
                  throw Error("Grid comparison missing");
                await new Promise(ok=>setTimeout(ok,200));
                return ["mesh-summary","mesh-shift","mesh-max"].map(id=>get(id).textContent).join(", ");
            """
            print(try await web.callAsyncJavaScript(mesh, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            try await snapshot(web, "EMCRAFT_MESH_SCREENSHOT")
            let diagnostics = wait + """
                if(get("diagnostics-open").disabled) throw Error('Missing diagnostics button');
                get("diagnostics-open").click();
                if(!get("diagnostics").open || !get("diagnostics-missing").hidden)
                    throw Error("Missing grid diagnostics");
                if(get("geometry-checks").hidden||!get("geometry-checks").textContent.includes("复数"))
                    throw Error("No complex mesh delta");
                for (const key of Object.keys(fine)) {
                  const cells=Array.from(document.querySelectorAll('#diagnostics-table [data-metric="'+key+'"] td'));
                  if (cells.length!==2 || cells[0].textContent!==String(coarse[key]) || cells[1].textContent!==String(fine[key])) {
                    throw Error("Diagnostics mismatch for "+key);
                  }
                }
                await new Promise(ok=>setTimeout(ok,200));
                return get("diagnostics-status").textContent+" · "+get("diagnostics-time").textContent;
            """
            print(try await web.callAsyncJavaScript(diagnostics, arguments: [
                "coarse": example.convergence.coarse_discretization.cells, "fine": example.discretization.cells
            ], in: nil, contentWorld: .page) ?? "-")
            try await snapshot(web, "EMCRAFT_DIAGNOSTICS_SCREENSHOT")
            let stop = wait + """
                get("diagnostics-close").click();
                if (get("diagnostics").open) throw Error("Diagnostics failed to close");
                get("view-point").click();
                const original = get("sim").textContent;
                const select = (id,value) => {
                  get(id).value=value;
                  get(id).dispatchEvent(new Event("input"));
                };
                const originalMesh=get("mesh").value;
                select("mesh","preview");
                if (!get("converge").disabled || !get("view-mesh").disabled || !get("export").disabled || !get("diagnostics-open").disabled)
                  throw Error("Preview allowed convergence or stale output");
                select("mesh",originalMesh);
                select("port-mode","point");
                if (!get("port_width_mm").disabled || !get("view-mesh").disabled)
                  throw Error("Point port retained distributed-port data");
                select("port-mode","width");
                if (get("converge").disabled || get("view-mesh").disabled || get("sim").textContent!==original)
                  throw Error("Restoring verified model did not restore its results");
                for (const action of ["solve","converge","fields",...(hasRuns?["adaptive"]:[])]) {
                  if(action==="adaptive") {
                    get("precision-open").click();
                    get("adaptive").click();
                    for(let i=0; i<600 && get("stop").hidden; ++i)
                      await new Promise(ok=>setTimeout(ok,30));
                  } else document.querySelector("[data-command="+action+"]").click();
                  if (get('stop').hidden || !get('export').disabled) throw Error('PCB solve did not start');
                  let observed=false;
                  try {
                    for (let i=0; i<1200 && !get('stop').hidden; ++i) {
                      const progress=action==="adaptive"?get("adaptive-progress").firstElementChild:get("progress");
                      if(action==="adaptive"&&get("pass-number").textContent.indexOf("1 / ")<0)
                         throw Error("Adaptive progress missing");
                      const label=action==="converge"?"网格":"步";
                      if (progress && progress.value>0 && progress.value<1 && get('progress-message').textContent.includes(label)) {
                        observed=true;
                        break;
                      }
                      await new Promise(ok=>setTimeout(ok,50));
                    }
                  } finally {
                    if (!get('stop').hidden) get('stop').click();
                    await wait();
                  }
                  if (!observed) throw Error('No solver progress: '+get('state').textContent);
                  if (!get('stop').hidden || !get('state').textContent.includes('已停止') ||
                      get('sim').textContent!==original || get('export').disabled!==\(exportBlocked) || get('view-mesh').disabled) {
                      throw Error('Stop failed to preserve prior data for '+action);
                  }
                }
                // A fresh request immediately after cancellation must be unaffected.
                document.querySelector('[data-command=new]').click();
                await wait();
                if (!get('name').value.includes('未命名') || get('sim').textContent!==original)
                  throw Error('PCB validation after cancellation');
                get('switch-dipole').click();
                await wait();
                if (!get('s11').textContent.includes('13.37') || document.body.classList.contains('pcb'))
                  throw Error('Solver did not restart');
                return 'PCB progress, stop, validation and restart passed';
            """
            print(try await web.callAsyncJavaScript(stop, arguments: ["hasRuns": example.adaptive != nil], in: nil, contentWorld: .page) ?? "-")
            let patch = Bundle.main.url(forResource: "series-load", withExtension: "emcraft")!
            let settle = wait + """
                const p=JSON.parse(projectText);
                delete p.coax;
                p.substrate.loss_tangent=0;
                Object.assign(p.components[0],{r_ohm:0,l_nh:1,c_pf:0.4});
                await loadProject(JSON.stringify(p));
                const done=async()=>{
                  for (let i=0;i<1800 && !get('stop').hidden;++i)
                    await new Promise(ok=>setTimeout(ok,50));
                  await wait();
                };
                get("fields").click();
                await done();
                if(!report?.fields&&!passiveFailure?.fields) throw Error("Field command failed: "+get("state").textContent);
                if (get('settle').hidden || !get('export').disabled)
                    throw Error('Late transient unavailable: '+get('state').textContent);
                get('settle').click();
                if(get('stop').hidden) throw Error('Settle did not start');
                await done();
                if (!get('settle').hidden || get('export').disabled || !report?.observation ||
                    report.steps<=report.observation.nominal_steps || report.tail_db>=-40 ||
                    report.observation.nominal_tail_db<=-40)
                    throw Error('Extended sweep failed: '+get('state').textContent);
                if(!report.fields || get("pcb-pattern").hidden || report.fields.mhz!==p.target_mhz)
                    throw Error("Extended fields lost");
                return 'Extended sweep: '+report.observation.nominal_steps+' to '+report.steps+' steps';
            """
            print(try await web.callAsyncJavaScript(settle, arguments: [
                "projectText": try readText(patch)
            ], in: nil, contentWorld: .page) ?? "-")
            exit(0)
        } catch {
            print(error as NSError, (error as NSError).userInfo)
            exit(1)
        }
    }
}

@MainActor
private func snapshot(_ web: WKWebView, _ variable: String) async throws {
    guard let path = ProcessInfo.processInfo.environment[variable] else { return }
    let config = WKSnapshotConfiguration()
    config.snapshotWidth = 1440
    let shot = try await web.takeSnapshot(configuration: config)
    guard let tiff = shot.tiffRepresentation,
          let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) else { exit(2) }
    try png.write(to: URL(fileURLWithPath: path))
}

private func verifyMeasurement() throws {
    let files = FileManager.default
    let dir = files.temporaryDirectory.appendingPathComponent("emcraft-test-\(UUID())")
    try files.createDirectory(at: dir, withIntermediateDirectories: false)
    defer { try? files.removeItem(at: dir) }
    let source = dir.appendingPathComponent("input.s1p")
    let destination = dir.appendingPathComponent("translated.s1p")
    let input = "! VNA format test\n# GHz S MA R 75\n2.45 0.33 -40\n"
    try input.write(to: source, atomically: true, encoding: .utf8)
    let config = """
        {"length_mm":100,"inner_diameter_mm":0.5,"shield_inner_diameter_mm":1.674,
         "er":2.1,"loss_db_per_m":1,"deembed_mm":40}
    """
    let tool = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/emcraft")
    let text = try Solver.run("deembed", project: config, executable: tool, stop: DispatchSemaphore(value: 0),
                              measurement: source) { _, _, _, _, _ in }
    try saveTrace(text, source: source, destination: destination)
    guard try readText(destination) == text, text.contains("# MHz S RI R 75"),
          text.contains("VNA format test"), text.contains("40 mm") else {
        throw HostError("Invalid converted measurement")
    }
    let link = dir.appendingPathComponent("link.s1p")
    let alias = dir.appendingPathComponent("alias.s1p")
    try files.linkItem(at: source, to: link)
    try files.createSymbolicLink(at: alias, withDestinationURL: source)
    for url in [source, link, alias] {
        do { try saveTrace(text, source: source, destination: url) }
        catch is HostError { continue }
        throw HostError("Original VNA trace would be replaced")
    }
    guard try readText(source) == input else { throw HostError("Original trace lost") }
    let fixture = dir.appendingPathComponent("fixture.s2p")
    let pair = "# GHz S RI R 75\n2.4 0 0 1 0 1 0 0 0\n2.5 0 0 1 0 1 0 0 0\n"
    try pair.write(to: fixture, atomically: true, encoding: .utf8)
    let out = try Solver.run("fixture", project: "", executable: tool, stop: DispatchSemaphore(value: 0),
                             measurement: source, fixture: fixture) { _, _, _, _, _ in }
    guard out.contains("fixture removed"), out.contains("# MHz S RI R 75") else {
        throw HostError("Invalid S2P result")
    }
    let twin = dir.appendingPathComponent("alternate.s1p")
    try files.linkItem(at: fixture, to: twin)
    for url in [source, fixture, twin] {
        do { try saveTrace(out, source: source, destination: url, fixture: fixture) }
        catch is HostError { continue }
        throw HostError("Input would be replaced")
    }
    try saveTrace(out, source: source, destination: destination, fixture: fixture)
    guard try readText(destination) == out, try readText(fixture) == pair else {
        throw HostError("Bad saved S2P result")
    }
    let board = Bundle.main.url(forResource: "guarded-patch-report", withExtension: "json")!
    let reference = dir.appendingPathComponent("check.s1p")
    let curve = "# MHz S RI R 50\n6000 0.9 0\n7000 0.7 0\n8000 0.6 0\n9000 0.7 0\n10000 0.9 0\n"
    try curve.write(to: reference, atomically: true, encoding: .utf8)
    let evaluation = try Solver.run("assess", project: readText(board, maxBytes: 64*1024*1024),
                                    executable: tool, stop: DispatchSemaphore(value: 0),
                                    measurement: reference) { _, _, _, _, _ in }
    let record = try JSONSerialization.jsonObject(with: Data(evaluation.utf8)) as? [String: Any]
    guard let checks = record?["items"] as? [[String: Any]], checks.count == 7,
          record?["status"] as? String != "pass", record?["kind"] as? String == "measurement"
    else { throw HostError("Invalid assessment bridge") }
    print("S2P, both source protections and independent S1P assessment passed")
    print("VNA CLI bridge, separate output and source protection passed")
}
