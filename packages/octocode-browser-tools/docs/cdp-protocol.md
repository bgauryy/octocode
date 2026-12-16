# CDP protocol

Load for methods outside built-in ops/recipes, unfamiliar domains, or worker/browser-scope routing.

## Live schema (`protocol`) and validation (`cdp`)

Reads and caches `/json/protocol` under `.octocode/octocode-browser-tools/tmp/protocol-cache/` (docs: <https://chromedevtools.github.io/devtools-protocol/>).

| Call | Output |
| --- | --- |
| `protocol *` | `25` domains/page `{name, commands, events, needsEnable, dependencies, experimental}` (`next` pages `/domains`). |
| `protocol <Domain>` | Members, flags, policy, `enable`, `startsEmitting`, optional `playbook`, `docsUrl`. |
| `protocol <Domain.member>` | Inline parameter/return types, enums, policy, `docsUrl`. |
| `protocol --search <kw>` | Ranked name/param/description hits (`25`/page; `next` pages `/hits`). |

`cdp` checks policy first, then validates required params, primitives, enums, and `$ref` shapes (`$step` pointers validate at run time); unknown methods fail with nearest matches, while unknown params warn and still send.

## Scope routing and domain enablement

| `scope` | Behavior |
| --- | --- |
| `auto` (default) | Page session first; retries once on browser socket for non-executing wrong-scope errors (`-32601` for sent method, `Not allowed`, `only supported on the Browser target`). `[UNSUPPORTED]` if both return `-32601`. |
| `page` / `browser` | Page session only, or browser WebSocket only (needs no open tab). |

- **`enable`**: `enable: ["CSS", ...]` orders prerequisites (`DOM` → `CSS`), and `not enabled` errors auto-enable and retry once (`Fetch` and parameterized enables like `BluetoothEmulation`/`PerformanceTimeline` require explicit `cdp` calls).
- **Replay & lifetime**: Consecutive `listen` steps install before domain enablement to capture initial replay. Enables and `CONNECTION_OVERRIDE_METHODS` end with the call's socket — batch in one `run` or persist with `open.emulation`.

## Workers and connection ownership

[Network captures](storage-and-network.md#request-inventory-then-detail) auto-attach protocol-related child frames/workers; unrelated workers need `Target.getTargets` (`scope: "browser"`) and flattened attachment in one `run`:

```json chrome=run
{"connection":{"port":9222,"target":"<observed-page-id>"},"plan":{"steps":[
  {"op":"cdp","method":"Target.attachToTarget","scope":"browser","params":{"targetId":"<observed-worker-id>","flatten":true}},
  {"op":"listen","id":"worker-console","event":"Runtime.consoleAPICalled","session":{"$step":1,"pointer":"/sessionId"}},
  {"op":"cdp","method":"Runtime.getIsolateId","session":{"$step":1,"pointer":"/sessionId"}},
  {"op":"cdp","method":"Target.detachFromTarget","scope":"browser","params":{"sessionId":{"$step":1,"pointer":"/sessionId"}}}
]}}
```

With `waitForDebuggerOnStart: true`, enable domains and call `Runtime.runIfWaitingForDebugger` so the target resumes.

## Safety policy

`cdp-policy.mts` requires `acknowledge: true` for the methods below (plus `Target.sendMessageToTarget` inner messages and deprecated `redirect` twins); unlisted read/diagnostic methods and viewport/media/CPU/touch/locale emulation run freely. Host `script` modules hard-block `Browser.close`, `Browser.crash`, `Browser.crashGpuProcess`, `Page.crash`, `Page.close`, `Security.setIgnoreCertificateErrors`, `Target.setRemoteLocations`, `Target.exposeDevToolsProtocol`, `Target.sendMessageToTarget`, and `WebMCP.invokeTool`.

| Method | Why |
|---|---|
| `Browser.close` | closes the whole browser and every tab in it (prefer cleanup for a browser this package launched) |
| `Browser.crash` | deliberately crashes the browser process and every tab |
| `Browser.crashGpuProcess` | deliberately crashes the GPU process, which can blank every tab |
| `Page.crash` | deliberately crashes the page process and loses its state (use goto or reload to reset a page) |
| `Page.close` | closes the page without releasing engine state (prefer --close-tab, or cleanup for a browser this package launched) |
| `Security.setIgnoreCertificateErrors` | turns off certificate validation for every page (prefer fixing the certificate) |
| `Target.setRemoteLocations` | exposes the browser to remote debugging locations (prefer loopback only) |
| `Target.exposeDevToolsProtocol` | hands the DevTools protocol to page scripts |
| `Browser.grantPermissions` | grants site permissions (camera, location, clipboard...) |
| `Runtime.evaluate` | runs arbitrary JavaScript in the page; for reading state use the evaluate plan op |
| `Runtime.callFunctionOn` | runs arbitrary JavaScript in the page; for reading state use the evaluate plan op |
| `Runtime.compileScript` | compiles arbitrary JavaScript in the page; for reading state use the evaluate plan op |
| `Runtime.runScript` | runs arbitrary JavaScript in the page; for reading state use the evaluate plan op |
| `Browser.setPermission` | changes a site permission |
| `Browser.resetPermissions` | resets every site permission |
| `Browser.setDownloadBehavior` | lets pages write files to disk |
| `Network.setCookie` | writes a cookie into the profile |
| `Network.setCookies` | writes cookies into the profile |
| `Network.deleteCookies` | deletes cookies from the profile |
| `Network.clearBrowserCookies` | deletes every cookie |
| `Network.getAllCookies` | reads every cookie value, secrets included |
| `Network.getCookies` | reads cookie values, secrets included |
| `Network.setExtraHTTPHeaders` | adds headers to every request |
| `Network.setRequestInterception` | intercepts and can alter requests |
| `Storage.getCookies` | reads cookie values, secrets included |
| `Storage.setCookies` | writes cookies into the profile |
| `Storage.clearCookies` | deletes cookies from the profile |
| `Storage.clearDataForOrigin` | erases stored site data |
| `DOMStorage.setDOMStorageItem` | writes site storage |
| `IndexedDB.clearObjectStore` | erases stored site data |
| `IndexedDB.deleteDatabase` | erases a site database |
| `CacheStorage.deleteCache` | erases a site cache |
| `Page.setBypassCSP` | disables the page content security policy |
| `Page.addScriptToEvaluateOnNewDocument` | runs a script in every later document of the page |
| `Emulation.setGeolocationOverride` | changes the location sites see |
| `Page.setGeolocationOverride` | deprecated twin of `Emulation.setGeolocationOverride` |
| `Page.deleteCookie` | deprecated twin of `Network.deleteCookies` |
| `Page.setDownloadBehavior` | deprecated twin of `Browser.setDownloadBehavior` |
| `Page.addScriptToEvaluateOnLoad` | deprecated twin of `Page.addScriptToEvaluateOnNewDocument` |
| `Security.setOverrideCertificateErrors` | changes how certificate errors are handled for every page |
| `Security.handleCertificateError` | continues past a certificate error |
| `WebAuthn.addVirtualAuthenticator` | adds a fake authenticator |
| `WebAuthn.addCredential` | stores a credential |
| `WebAuthn.getCredentials` | reads stored credentials |
| `Fetch.fulfillRequest` | answers a request with a made-up reply |
| `Fetch.continueRequest` | modifies traffic in flight |
| `Fetch.failRequest` | drops traffic in flight |
| `Storage.getTrustTokens` | reads Private State Token issuers and counts the browser holds |
| `Storage.getPrivateVerificationTokens` | reads the private verification tokens the browser holds |
| `Storage.overrideQuotaForOrigin` | changes the storage quota a site sees |
| `Storage.deleteStorageBucket` | erases a storage bucket (known to crash some Chrome builds) |
| `Storage.clearTrustTokens` | erases Private State Tokens |
| `Storage.clearDataForStorageKey` | erases stored site data |
| `IndexedDB.requestData` | reads stored site records, secrets included |
| `IndexedDB.getMetadata` | reads site database metadata |
| `IndexedDB.deleteObjectStoreEntries` | erases records of a site database |
| `CacheStorage.requestCachedResponse` | reads a cached response body |
| `CacheStorage.requestEntries` | lists the entries of a site cache |
| `CacheStorage.deleteEntry` | erases an entry of a site cache |
| `DOMStorage.getDOMStorageItems` | reads site storage values, secrets included |
| `DOMStorage.removeDOMStorageItem` | erases a site storage item |
| `DOMStorage.clear` | erases a site storage |
| `Input.dispatchKeyEvent` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Input.dispatchMouseEvent` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Input.dispatchTouchEvent` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Input.dispatchDragEvent` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Input.insertText` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Input.imeSetComposition` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Input.synthesizePinchGesture` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Input.synthesizeScrollGesture` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Input.synthesizeTapGesture` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Input.setIgnoreInputEvents` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Input.emulateTouchFromMouseEvent` | sends raw input to the page without the act operation actionability checks (prefer act) |
| `Autofill.trigger` | fills a form with stored autofill data |
| `Autofill.setAddresses` | replaces the autofill addresses the browser holds |
| `Extensions.loadUnpacked` | installs an extension from disk |
| `Extensions.uninstall` | removes an extension |
| `Extensions.clearStorageItems` | changes extension storage |
| `Extensions.setStorageItems` | changes extension storage |
| `PWA.install` | installs a web app on the system |
| `PWA.launch` | launches an installed web app |
| `PWA.uninstall` | uninstalls a web app |
| `FedCm.selectAccount` | signs in through the federated login dialog |
| `FedCm.dismissDialog` | dismisses the federated login dialog |
| `FedCm.clickDialogButton` | clicks a federated login dialog button |
| `FedCm.openUrl` | opens a link from the federated login dialog |
| `DigitalCredentials.setVirtualWalletBehavior` | installs a virtual digital wallet that answers credential requests |
| `WebMCP.invokeTool` | invokes a page-declared WebMCP tool |
| `WebAuthn.removeCredential` | removes stored credentials |
| `WebAuthn.clearCredentials` | removes stored credentials |
| `BluetoothEmulation.enable` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.setSimulatedCentralState` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.disable` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.simulatePreconnectedPeripheral` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.simulateAdvertisement` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.simulateGATTOperationResponse` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.simulateCharacteristicOperationResponse` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.simulateDescriptorOperationResponse` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.addService` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.removeService` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.addCharacteristic` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.removeCharacteristic` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.addDescriptor` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.removeDescriptor` | drives virtual Bluetooth hardware the page can see |
| `BluetoothEmulation.simulateGATTDisconnection` | drives virtual Bluetooth hardware the page can see |
| `SmartCardEmulation.enable` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.disable` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.reportEstablishContextResult` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.reportReleaseContextResult` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.reportListReadersResult` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.reportGetStatusChangeResult` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.reportBeginTransactionResult` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.reportPlainResult` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.reportConnectResult` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.reportDataResult` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.reportStatusResult` | drives a virtual smart card reader the page can see |
| `SmartCardEmulation.reportError` | drives a virtual smart card reader the page can see |
| `Fetch.continueWithAuth` | answers an authentication challenge in flight |
| `Fetch.getResponseBody` | reads a paused response body |
| `Network.getResponseBody` | reads a response body, secrets included |
| `Network.loadNetworkResource` | fetches a URL through the browser with its credentials |
| `Network.setCacheDisabled` | changes caching for every request |
| `Network.emulateNetworkConditions` | changes the network conditions of every request |
| `Network.overrideNetworkState` | changes the network conditions of every request |
| `Network.replayXHR` | re-sends a request, side effects included |
| `Network.setBlockedURLs` | blocks matching requests for every page |
| `Debugger.setScriptSource` | rewrites running script source |
| `Debugger.setVariableValue` | changes a variable of a paused frame |
| `Debugger.evaluateOnCallFrame` | runs arbitrary JavaScript in a paused frame |
| `Debugger.setReturnValue` | changes the value a paused function returns |
| `Page.setInterceptFileChooserDialog` | takes over the page file chooser |
| `Page.setWebLifecycleState` | freezes or discards the page |
| `Page.navigateToHistoryEntry` | moves the page through its history |
| `Page.generateTestReport` | sends a report to the page reporting endpoint |
| `Page.setDocumentContent` | replaces the page document |
| `Emulation.setUserAgentOverride` | changes the user agent every site sees |
| `Emulation.setScriptExecutionDisabled` | stops the page from running scripts |
| `Emulation.setTimezoneOverride` | changes the time zone sites see |
| `Emulation.setSensorOverrideReadings` | changes sensor readings sites see |
| `Browser.setWindowBounds` | moves or resizes the browser window |
| `Browser.setContentsSize` | resizes the page contents |
| `Browser.addPrivacySandboxEnrollmentOverride` | changes Privacy Sandbox enrollment |
| `Browser.getBrowserCommandLine` | reads the browser launch switches |
| `Browser.executeBrowserCommand` | runs a browser command |
| `Target.setAutoAttach` | attaches to every new target (set it per target, not browser-wide) |
| `Target.disposeBrowserContext` | destroys a browser context and its tabs |
| `Tethering.bind` | opens or closes a port on the host that reaches the browser |
| `Tethering.unbind` | opens or closes a port on the host that reaches the browser |
| `FileSystem.getDirectory` | reads a directory handle of the file system |
| `DOM.setFileInputFiles` | attaches local host files to page file inputs |
| `Network.getRequestPostData` | reads request POST bodies which may contain credentials |
| `Network.continueInterceptedRequest` | modifies or redirects live network requests |
| `Network.getResponseBodyForInterception` | reads intercepted network response bodies |
| `Fetch.enable` | intercepts browser network traffic |
| `Runtime.addBinding` | exposes host bindings into page JS context |

### Restricted URL schemes

Refused on `open.url`, `goto`, `newTab`, `tabs` URLs, and unacknowledged `Page.navigate` / `Target.createTarget` / `Network.loadNetworkResource` calls (`data:` and `about:blank` remain allowed; raw `cdp` requires `acknowledge: true`):

| Scheme | Why |
|---|---|
| `file:` | read files from the local disk |
| `chrome:` | open browser internals |
| `chrome-untrusted:` | open browser internals |
| `chrome-extension:` | open extension pages and files |
| `devtools:` | open browser internals |
| `view-source:` | read a page source through the browser |
| `javascript:` | run a script in the current page |
| `about:` | open browser internals; only `about:blank` is allowed |

## Domain dump and event recording (`check cdp-domain`)

`check` with `recipe: "cdp-domain"` enables `CDPDOM_DOMAIN` (such as `Performance`), optionally loads `CDPDOM_URL`, dumps parameterless `get*`/`is*`/`can*`/`request*`/`list*`/`query*` commands (+ `CDPDOM_METHODS`) into `domain-<Domain>.json` (or `domain-<Domain>/<method>.json` above `64 KB`) and `domain-<Domain>-index.json`, and records events for `CDPDOM_MS` (`2000` ms default) into `domain-<Domain>.jsonl` (`CDPDOM_MODE`: `dump` | `events` | `both`). Permission-gated methods and the `CDP_DOMAIN_HAZARDS` list below are skipped with reasons:

| Method | Why |
|---|---|
| `Emulation.setDisplayFeaturesOverride` | crashes the browser |
| `Storage.deleteStorageBucket` | crashes the browser |
| `Input.synthesizePinchGesture` | hangs without answering |
| `Page.waitForDebugger` | hangs without answering |
| `Storage.runBounceTrackingMitigations` | hangs without answering |
| `Memory.getDOMCountersForLeakDetection` | leaves the page unresponsive |
| `Memory.prepareForLeakDetection` | leaves the page unresponsive |
| `Memory.forciblyPurgeJavaScriptMemory` | discards page memory |
| `Debugger.pause` | pauses page execution |
| `Debugger.resume` | changes page execution |
| `Debugger.stepInto` | changes page execution |
| `Debugger.stepOver` | changes page execution |
| `Debugger.stepOut` | changes page execution |
| `Runtime.terminateExecution` | stops running page scripts |
| `Runtime.runIfWaitingForDebugger` | releases a target waiting for its debugger |
| `Page.stopLoading` | cancels the page load |
| `Page.reload` | reloads the page |
| `Page.startScreencast` | starts a frame stream |
| `Page.startScreenRecording` | starts a recording |
| `Profiler.start` | starts a profile that stays on |
| `Profiler.startPreciseCoverage` | starts coverage that stays on |
| `HeapProfiler.startSampling` | starts a profile that stays on |
| `HeapProfiler.startTrackingHeapObjects` | starts tracking that stays on |
| `Tracing.start` | starts a trace that stays on |
| `Tracing.end` | ends a trace another client started |
| `Browser.resetPermissions` | resets every site permission |
| `Log.clear` | erases log entries |
| `Network.clearBrowserCache` | erases the browser cache |
| `ServiceWorker.stopAllWorkers` | stops every service worker |
| `Target.createBrowserContext` | creates a browser context |
| `Target.attachToBrowserTarget` | attaches a new session |

## Streams and pagination

Drain `IO.read` (`readStream`) until `eof`, decode `base64Encoded` chunks individually before concatenating bytes, and close with `IO.close`. Append `HeapProfiler.addHeapSnapshotChunk` chunks until command completion, then page saved artifacts with `query`. Next: custom logic → [script-patterns.md](script-patterns.md); errors → [recovery.md](recovery.md).
