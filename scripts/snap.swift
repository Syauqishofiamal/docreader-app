// Screenshots a page with the Mac's own WebKit, for reviewing the UI.
// Build: swiftc -O scripts/snap.swift -o /tmp/snap
// Usage: snap <url> <out.png> [width=412] [height=860] [dark=0|1] [delayMs=1500]
// Prints any JavaScript errors the page raised.
import AppKit
import WebKit

let args = CommandLine.arguments
guard args.count >= 3, let url = URL(string: args[1]) else { print("usage: snap <url> <out.png> [w] [h] [dark] [delayMs]"); exit(64) }
let out = args[2]
let w = args.count > 3 ? Double(args[3]) ?? 412 : 412
let h = args.count > 4 ? Double(args[4]) ?? 860 : 860
let dark = args.count > 5 && args[5] == "1"
let delay = args.count > 6 ? (Double(args[6]) ?? 1500) / 1000 : 1.5

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
app.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
let cfg = WKWebViewConfiguration()
cfg.websiteDataStore = .nonPersistent()
cfg.userContentController.addUserScript(WKUserScript(
    // Off-screen pages are "hidden" and get no animation frames; use a timer instead.
    source: "window.requestAnimationFrame=cb=>setTimeout(()=>cb(performance.now()),16);window.cancelAnimationFrame=id=>clearTimeout(id);window.__errors=[];addEventListener('error',e=>__errors.push(e.message+' @'+e.lineno));addEventListener('unhandledrejection',e=>__errors.push('rejection: '+(e.reason&&e.reason.message||e.reason)));",
    injectionTime: .atDocumentStart, forMainFrameOnly: true))
let web = WKWebView(frame: NSRect(x: 0, y: 0, width: w, height: h), configuration: cfg)
let win = NSWindow(contentRect: NSRect(x: -5000, y: -5000, width: w, height: h), styleMask: [.borderless], backing: .buffered, defer: false)
win.contentView = web
win.appearance = app.appearance
win.orderBack(nil)

final class Delegate: NSObject, WKNavigationDelegate {
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) {
            // Finish CSS animations so the shot shows the end state.
            webView.evaluateJavaScript("document.getAnimations().forEach(a=>{try{a.finish()}catch(e){}});JSON.stringify(window.__errors||[])") { r, _ in
                if let s = r as? String, s != "[]" { print("JS errors: " + s) }
                webView.takeSnapshot(with: WKSnapshotConfiguration()) { img, _ in
                    guard let img, let tiff = img.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
                          let png = rep.representation(using: .png, properties: [:]) else { print("snapshot failed"); exit(1) }
                    do { try png.write(to: URL(fileURLWithPath: out)) } catch { print("write failed"); exit(1) }
                    exit(0)
                }
            }
        }
    }
}
let delegate = Delegate()
web.navigationDelegate = delegate
web.load(URLRequest(url: url))
DispatchQueue.main.asyncAfter(deadline: .now() + 25) { print("timeout"); exit(2) }
app.run()
