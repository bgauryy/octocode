// Strict, zero-any Chrome DevTools Protocol wire types for `cdp-connection.mts`.
// Pure compile-time types (`verbatimModuleSyntax` erases all imports at build time).

export type Payload = Record<string, unknown>;

export type TargetInfoPayload = {
  id?: string;
  targetId?: string;
  sessionId?: string;
  type?: string;
  title?: string;
  url?: string;
  attached?: boolean;
  openerId?: string;
  openerFrameId?: string;
  parentId?: string;
  parentFrameId?: string;
  browserContextId?: string;
  subtype?: string;
  [key: string]: unknown;
};

export type CdpCallFrame = {
  functionName: string;
  scriptId: string;
  url: string;
  lineNumber: number;
  columnNumber: number;
};

export type CdpStackTrace = {
  description?: string;
  callFrames: CdpCallFrame[];
  parent?: CdpStackTrace;
};

export type CdpObjectPreviewProperty = {
  name: string;
  type: string;
  value?: string;
  subtype?: string;
};

export type CdpRemoteObject<V = unknown> = {
  type?: string;
  subtype?: string;
  className?: string;
  value?: V;
  unserializableValue?: string;
  description?: string;
  objectId?: string;
  preview?: {
    type?: string;
    description?: string;
    overflow?: boolean;
    properties?: CdpObjectPreviewProperty[];
  };
  [key: string]: unknown;
};

export type CdpExceptionDetails = {
  exceptionId?: number;
  text: string;
  lineNumber?: number;
  columnNumber?: number;
  scriptId?: string;
  url?: string;
  stackTrace?: CdpStackTrace;
  exception?: CdpRemoteObject;
  executionContextId?: number;
  [key: string]: unknown;
};

export type CdpEvalResult<
  V = Record<string, unknown> & string & number & boolean,
> = {
  result?: CdpRemoteObject<V>;
  exceptionDetails?: CdpExceptionDetails;
  [key: string]: unknown;
};

// Note: `V = unknown` for untyped evaluation; callers reading structured fields narrow or pass `<V>`.
export type CdpEvaluateResult<V = unknown> = {
  result?: CdpRemoteObject<V>;
  exceptionDetails?: CdpExceptionDetails;
  [key: string]: unknown;
};

export type CdpDomNode = {
  nodeId: number;
  parentId?: number;
  backendNodeId: number;
  nodeType: number;
  nodeName: string;
  localName?: string;
  nodeValue?: string;
  childNodeCount?: number;
  children?: CdpDomNode[];
  attributes?: string[];
  frameId?: string;
  contentDocument?: CdpDomNode;
  shadowRoots?: CdpDomNode[];
  shadowRootType?: string;
  [key: string]: unknown;
};

export type CdpFrame = {
  id: string;
  parentId?: string;
  loaderId?: string;
  name?: string;
  url: string;
  urlFragment?: string;
  securityOrigin?: string;
  mimeType?: string;
  [key: string]: unknown;
};

export type CdpFrameResource = {
  url: string;
  type: string;
  mimeType: string;
  contentSize?: number;
  failed?: boolean;
  canceled?: boolean;
  [key: string]: unknown;
};

export type CdpFrameTree = {
  frame: CdpFrame;
  childFrames?: CdpFrameTree[];
  resources?: CdpFrameResource[];
  [key: string]: unknown;
};

export type CdpViewport = {
  pageX: number;
  pageY: number;
  clientWidth: number;
  clientHeight: number;
  scale?: number;
  zoom?: number;
  [key: string]: unknown;
};

export type CdpRect = {
  x: number;
  y: number;
  width: number;
  height: number;
};

export type CdpHeaders = Record<string, string>;

export type CdpNetworkRequest = {
  url: string;
  urlFragment?: string;
  method: string;
  headers: CdpHeaders;
  postData?: string;
  hasPostData?: boolean;
  initialPriority?: string;
  referrerPolicy?: string;
  [key: string]: unknown;
};

export type CdpNetworkResponse = {
  url: string;
  status: number;
  statusText: string;
  headers: CdpHeaders;
  headersText?: string;
  mimeType: string;
  charset?: string;
  connectionReused?: boolean;
  connectionId?: number;
  remoteIPAddress?: string;
  remotePort?: number;
  fromDiskCache?: boolean;
  fromServiceWorker?: boolean;
  fromPrefetchCache?: boolean;
  encodedDataLength: number;
  timing?: Record<string, number>;
  protocol?: string;
  securityState?: string;
  [key: string]: unknown;
};

export type CdpCookie = {
  name: string;
  value: string;
  domain: string;
  path: string;
  expires: number;
  size: number;
  httpOnly: boolean;
  secure: boolean;
  session: boolean;
  sameSite?: 'Strict' | 'Lax' | 'None';
  priority?: 'Low' | 'Medium' | 'High';
  sameParty?: boolean;
  sourceScheme?: 'Unset' | 'NonSecure' | 'Secure';
  sourcePort?: number;
  partitionKey?:
    string | { topLevelSite: string; hasCrossSiteAncestor?: boolean };
  partitionKeyOpaque?: boolean;
  [key: string]: unknown;
};

export type CdpAxValue = {
  type?: string;
  value?: unknown;
  [key: string]: unknown;
};

export type CdpAxStringValue = {
  type?: string;
  value?: string;
  [key: string]: unknown;
};

export type CdpAxProperty = {
  name: string;
  value?: CdpAxValue;
};

export type CdpAxNode = {
  nodeId: string;
  ignored?: boolean;
  ignoredReasons?: { name: string }[];
  role?: CdpAxStringValue;
  chromeRole?: CdpAxStringValue;
  name?: CdpAxStringValue;
  description?: CdpAxStringValue;
  value?: CdpAxValue;
  properties?: CdpAxProperty[];
  parentId?: string;
  childIds?: string[];
  backendDOMNodeId?: number;
  frameId?: string;
  [key: string]: unknown;
};

export type CdpSnapshotDocument = {
  documentURL?: number;
  baseURL?: number;
  frameId?: number;
  nodes: {
    parentIndex: number[];
    nodeType: number[];
    nodeName: number[];
    nodeValue: number[];
    backendNodeId: number[];
    attributes: number[][];
    isClickable?: { index: number[] };
    [key: string]: unknown;
  };
  layout: {
    nodeIndex: number[];
    bounds: number[][];
    styles: number[][];
    text: number[];
    paintOrders?: number[];
    [key: string]: unknown;
  };
  scrollOffsetX?: number;
  scrollOffsetY?: number;
  contentWidth?: number;
  contentHeight?: number;
  [key: string]: unknown;
};

export type CdpProtocolEntry = {
  name: string;
  id?: string;
  description?: string;
  experimental?: boolean;
  deprecated?: boolean;
  parameters?: {
    name: string;
    type?: string;
    $ref?: string;
    optional?: boolean;
    enum?: string[];
    description?: string;
  }[];
  returns?: {
    name: string;
    type?: string;
    $ref?: string;
    optional?: boolean;
    description?: string;
  }[];
  properties?: {
    name: string;
    type?: string;
    $ref?: string;
    optional?: boolean;
    description?: string;
  }[];
  [key: string]: unknown;
};

export type CdpProtocolDomain = {
  domain: string;
  description?: string;
  experimental?: boolean;
  deprecated?: boolean;
  dependencies?: string[];
  commands?: CdpProtocolEntry[];
  events?: CdpProtocolEntry[];
  types?: CdpProtocolEntry[];
  [key: string]: unknown;
};

export type CdpProtocolSchema = {
  version?: { major?: string; minor?: string };
  domains: CdpProtocolDomain[];
  [key: string]: unknown;
};

export type CdpCoverageRange = {
  startOffset: number;
  endOffset: number;
  count: number;
};

export type CdpScriptCoverage = {
  scriptId: string;
  url: string;
  functions: {
    functionName: string;
    ranges: CdpCoverageRange[];
    isBlockCoverage?: boolean;
  }[];
};

export type CdpRuleUsage = {
  styleSheetId: string;
  startOffset: number;
  endOffset: number;
  used: boolean;
};

export type CdpIdbKeyPath = {
  type?: string;
  string?: string;
  array?: string[];
};

export type CdpIdbDataEntry = {
  key: CdpRemoteObject;
  primaryKey: CdpRemoteObject;
  value: CdpRemoteObject;
};

export type CdpIdbObjectStore = {
  name: string;
  keyPath?: CdpIdbKeyPath;
  autoIncrement: boolean;
  indexes: {
    name: string;
    keyPath?: CdpIdbKeyPath;
    unique: boolean;
    multiEntry: boolean;
  }[];
};

export type CdpMethodReturns = {
  'Accessibility.getFullAXTree': { nodes: CdpAxNode[] } & Payload;
  'Accessibility.getPartialAXTree': { nodes: CdpAxNode[] } & Payload;
  'Browser.getVersion': {
    protocolVersion: string;
    product: string;
    revision: string;
    userAgent: string;
    jsVersion: string;
  } & Payload;
  'CSS.stopRuleUsageTracking': { ruleUsage: CdpRuleUsage[] } & Payload;
  'CacheStorage.requestCacheNames': {
    caches: {
      cacheId: string;
      securityOrigin: string;
      storageKey?: string;
      cacheName: string;
    }[];
  } & Payload;
  'CacheStorage.requestEntries': {
    cacheDataEntries: {
      requestURL: string;
      requestMethod: string;
      requestHeaders: { name: string; value: string }[];
      responseTime: number;
      responseStatus: number;
      responseStatusText: string;
      responseType: string;
      responseHeaders: { name: string; value: string }[];
    }[];
    returnCount: number;
  } & Payload;
  'DOM.describeNode': { node: CdpDomNode } & Payload;
  'DOM.getContentQuads': { quads: number[][] } & Payload;
  'DOM.getDocument': { root: CdpDomNode } & Payload;
  'DOM.getFrameOwner': { backendNodeId: number; nodeId?: number } & Payload;
  'DOM.getNodeForLocation': {
    backendNodeId: number;
    frameId: string;
    nodeId?: number;
  } & Payload;
  'DOM.getOuterHTML': { outerHTML: string } & Payload;
  'DOM.querySelector': { nodeId: number } & Payload;
  'DOM.querySelectorAll': { nodeIds: number[] } & Payload;
  'DOM.requestNode': { nodeId: number } & Payload;
  'DOM.resolveNode': { object: CdpRemoteObject } & Payload;
  'DOMSnapshot.captureSnapshot': {
    documents: CdpSnapshotDocument[];
    strings: string[];
  } & Payload;
  'DOMStorage.getDOMStorageItems': { entries: [string, string][] } & Payload;
  'Debugger.getScriptSource': {
    scriptSource: string;
    bytecode?: string;
  } & Payload;
  'Extensions.loadUnpacked': { id: string } & Payload;
  'IO.read': {
    base64Encoded?: boolean;
    data: string;
    eof: boolean;
  } & Payload;
  'IndexedDB.getMetadata': {
    entriesCount: number;
    keyGeneratorValue: number;
  } & Payload;
  'IndexedDB.requestData': {
    objectStoreDataEntries: CdpIdbDataEntry[];
    hasMore: boolean;
  } & Payload;
  'IndexedDB.requestDatabase': {
    databaseWithObjectStores: {
      name: string;
      version: number;
      objectStores: CdpIdbObjectStore[];
    };
  } & Payload;
  'IndexedDB.requestDatabaseNames': { databaseNames: string[] } & Payload;
  'Network.getAllCookies': { cookies: CdpCookie[] } & Payload;
  'Network.getCookies': { cookies: CdpCookie[] } & Payload;
  'Network.getResponseBody': {
    body: string;
    base64Encoded: boolean;
  } & Payload;
  'Network.loadNetworkResource': {
    resource: {
      success: boolean;
      netError?: number;
      netErrorName?: string;
      httpStatusCode?: number;
      stream?: string;
      headers?: CdpHeaders;
    };
  } & Payload;
  'Octocode.groupTabs': {
    groupId?: number;
    windowId?: number;
    tabIds?: number[];
  } & Payload;
  'Page.addScriptToEvaluateOnNewDocument': { identifier: string } & Payload;
  'Page.captureScreenshot': { data: string } & Payload;
  'Page.captureSnapshot': { data: string } & Payload;
  'Page.createIsolatedWorld': { executionContextId: number } & Payload;
  'Page.getFrameTree': { frameTree: CdpFrameTree } & Payload;
  'Page.getLayoutMetrics': {
    layoutViewport: CdpViewport;
    visualViewport: CdpViewport;
    contentSize: CdpRect;
    cssLayoutViewport: CdpViewport;
    cssVisualViewport: CdpViewport;
    cssContentSize: CdpRect;
  } & Payload;
  'Page.getNavigationHistory': {
    currentIndex: number;
    entries: {
      id: number;
      url: string;
      userTypedURL: string;
      title: string;
      transitionType: string;
    }[];
  } & Payload;
  'Page.getResourceContent': {
    content: string;
    base64Encoded: boolean;
  } & Payload;
  'Page.getResourceTree': { frameTree: CdpFrameTree } & Payload;
  'Page.navigate': {
    frameId: string;
    loaderId?: string;
    errorText?: string;
    isDownload?: boolean;
  } & Payload;
  'Page.printToPDF': { data: string; stream?: string } & Payload;
  'Performance.getMetrics': {
    metrics: { name: string; value: number }[];
  } & Payload;
  'Profiler.takePreciseCoverage': {
    result: CdpScriptCoverage[];
    timestamp: number;
  } & Payload;
  'Runtime.callFunctionOn': CdpEvaluateResult;
  'Runtime.evaluate': CdpEvaluateResult;
  'Storage.getCookies': { cookies: CdpCookie[] } & Payload;
  'Storage.getStorageKeyForFrame': { storageKey: string } & Payload;
  'Target.attachToTarget': { sessionId: string } & Payload;
  'Target.createBrowserContext': { browserContextId: string } & Payload;
  'Target.createTarget': { targetId: string } & Payload;
  'Target.getTargetInfo': { targetInfo: TargetInfoPayload } & Payload;
  'Target.getTargets': {
    targetInfos: (TargetInfoPayload & {
      targetId: string;
      type: string;
      title: string;
      url: string;
      attached: boolean;
      parentId?: string;
    })[];
  } & Payload;
  'WebMCP.invokeTool': { invocationId: string } & Payload;
};

export type CdpEventParams = {
  'Browser.downloadWillBegin': {
    frameId: string;
    guid: string;
    url: string;
    suggestedFilename: string;
  } & Payload;
  'Browser.downloadProgress': {
    guid: string;
    totalBytes: number;
    receivedBytes: number;
    state: 'inProgress' | 'completed' | 'canceled';
    filePath?: string;
  } & Payload;
  'CSS.styleSheetAdded': {
    header: {
      styleSheetId: string;
      frameId: string;
      sourceURL: string;
      title?: string;
      ownerNode?: number;
      disabled?: boolean;
      isInline?: boolean;
      isMutable?: boolean;
      isConstructed?: boolean;
      startLine?: number;
      startColumn?: number;
      length?: number;
      endLine?: number;
      endColumn?: number;
    };
  } & Payload;
  'Debugger.scriptParsed': {
    scriptId: string;
    url: string;
    startLine: number;
    startColumn: number;
    endLine: number;
    endColumn: number;
    executionContextId: number;
    hash: string;
    executionContextAuxData?: {
      isDefault?: boolean;
      type?: string;
      frameId?: string;
    };
    sourceMapURL?: string;
    hasSourceURL?: boolean;
    isModule?: boolean;
    length?: number;
    scriptLanguage?: string;
  } & Payload;
  'FedCm.dialogClosed': { dialogId: string } & Payload;
  'FedCm.dialogShown': {
    dialogId: string;
    dialogType: string;
    accounts: Payload[];
    title: string;
    subtitle?: string;
  } & Payload;
  'Fetch.requestPaused': {
    requestId: string;
    request: CdpNetworkRequest;
    frameId: string;
    resourceType: string;
    responseErrorReason?: string;
    responseStatusCode?: number;
    responseStatusText?: string;
    responseHeaders?: { name: string; value: string }[];
    networkId?: string;
  } & Payload;
  'HeapProfiler.addHeapSnapshotChunk': { chunk: string } & Payload;
  'Input.dragIntercepted': {
    data: {
      items: {
        mimeType: string;
        data: string;
        title?: string;
        baseURL?: string;
      }[];
      files?: string[];
      dragOperationsMask: number;
    };
  } & Payload;
  'Log.entryAdded': {
    entry: {
      source: string;
      level: string;
      text: string;
      timestamp: number;
      url?: string;
      lineNumber?: number;
      stackTrace?: CdpStackTrace;
      networkRequestId?: string;
    };
  } & Payload;
  'Network.eventSourceMessageReceived': {
    requestId: string;
    timestamp: number;
    eventName: string;
    eventId: string;
    data: string;
  } & Payload;
  'Network.loadingFailed': {
    requestId: string;
    timestamp: number;
    type: string;
    errorText: string;
    canceled?: boolean;
    blockedReason?: string;
    corsErrorStatus?: Payload;
  } & Payload;
  'Network.loadingFinished': {
    requestId: string;
    timestamp: number;
    encodedDataLength: number;
  } & Payload;
  'Network.requestWillBeSent': {
    requestId: string;
    loaderId: string;
    documentURL: string;
    request: CdpNetworkRequest;
    timestamp: number;
    wallTime: number;
    initiator: {
      type?: string;
      url?: string;
      lineNumber?: number;
      stack?: CdpStackTrace;
    };
    redirectHasExtraInfo: boolean;
    redirectResponse?: CdpNetworkResponse;
    type?: string;
    frameId?: string;
    hasUserGesture?: boolean;
  } & Payload;
  'Network.requestWillBeSentExtraInfo': {
    requestId: string;
    associatedCookies: Payload[];
    headers: CdpHeaders;
  } & Payload;
  'Network.responseReceived': {
    requestId: string;
    loaderId: string;
    timestamp: number;
    type: string;
    response: CdpNetworkResponse;
    hasExtraInfo: boolean;
    frameId?: string;
  } & Payload;
  'Network.responseReceivedExtraInfo': {
    requestId: string;
    blockedCookies: Payload[];
    headers: CdpHeaders;
    resourceIPAddressSpace?: string;
    statusCode: number;
    headersText?: string;
  } & Payload;
  'Network.webSocketCreated': {
    requestId: string;
    url: string;
    initiator?: { type?: string };
  } & Payload;
  'Network.webSocketClosed': {
    requestId: string;
    timestamp: number;
  } & Payload;
  'Network.webSocketFrameError': {
    requestId: string;
    timestamp: number;
    errorMessage: string;
  } & Payload;
  'Network.webSocketFrameReceived': {
    requestId: string;
    timestamp: number;
    response: { opcode: number; mask: boolean; payloadData: string };
  } & Payload;
  'Network.webSocketFrameSent': {
    requestId: string;
    timestamp: number;
    response: { opcode: number; mask: boolean; payloadData: string };
  } & Payload;
  'Network.webSocketHandshakeResponseReceived': {
    requestId: string;
    timestamp: number;
    response: { status: number; statusText: string; headers: CdpHeaders };
  } & Payload;
  'Network.webSocketWillSendHandshakeRequest': {
    requestId: string;
    timestamp: number;
    wallTime: number;
    request: { headers: CdpHeaders };
  } & Payload;
  'Page.fileChooserOpened': {
    frameId: string;
    mode: 'selectSingle' | 'selectMultiple';
    backendNodeId?: number;
  } & Payload;
  'Page.frameNavigated': {
    frame: CdpFrame;
    type?: string;
  } & Payload;
  'Page.javascriptDialogOpening': {
    url: string;
    frameId?: string;
    message: string;
    type: 'alert' | 'confirm' | 'prompt' | 'beforeunload';
    hasBrowserHandler: boolean;
    defaultPrompt?: string;
  } & Payload;
  'Page.lifecycleEvent': {
    frameId: string;
    loaderId: string;
    name: string;
    timestamp: number;
  } & Payload;
  'Page.loadEventFired': { timestamp: number } & Payload;
  'Page.navigatedWithinDocument': {
    frameId: string;
    url: string;
    navigationType?: string;
  } & Payload;
  'Page.screencastFrame': {
    data: string;
    metadata: Payload;
    sessionId: number;
  } & Payload;
  'Page.windowOpen': {
    url: string;
    windowName: string;
    windowFeatures: string[];
    userGesture: boolean;
  } & Payload;
  'Runtime.consoleAPICalled': {
    type: string;
    args: CdpRemoteObject[];
    executionContextId: number;
    timestamp: number;
    stackTrace?: CdpStackTrace;
    context?: string;
  } & Payload;
  'Runtime.exceptionThrown': {
    timestamp: number;
    exceptionDetails: CdpExceptionDetails;
  } & Payload;
  'ServiceWorker.workerErrorReported': {
    errorMessage: {
      errorMessage: string;
      registrationId: string;
      versionId: string;
      sourceURL: string;
      lineNumber: number;
      columnNumber: number;
    };
  } & Payload;
  'ServiceWorker.workerRegistrationUpdated': {
    registrations: {
      registrationId: string;
      scopeURL: string;
      isDeleted?: boolean;
    }[];
  } & Payload;
  'ServiceWorker.workerVersionUpdated': {
    versions: {
      versionId: string;
      registrationId: string;
      scriptURL: string;
      runningStatus: string;
      status: string;
      scriptLastModified?: number;
      scriptResponseTime?: number;
      controlledClients?: string[];
      targetId?: string;
    }[];
  } & Payload;
  'Target.attachedToTarget': {
    sessionId: string;
    targetInfo: TargetInfoPayload;
    waitingForDebugger: boolean;
  } & Payload;
  'Target.detachedFromTarget': {
    sessionId: string;
    targetId?: string;
  } & Payload;
  'Tracing.tracingComplete': {
    dataLossOccurred: boolean;
    stream?: string;
    traceFormat?: string;
    streamCompression?: string;
  } & Payload;
  'WebMCP.toolResponded': {
    invocationId: string;
    status: string;
    output?: unknown;
    errorText?: string;
    exceptionDetails?: CdpExceptionDetails;
  } & Payload;
  'WebMCP.toolsAdded': {
    tools: {
      frameId: string;
      name: string;
      description?: string;
      inputSchema?: Record<string, unknown>;
      annotations?: {
        readOnly?: boolean;
        autosubmit?: boolean;
        [key: string]: unknown;
      };
      backendNodeId?: number;
      stackTrace?: unknown;
      [key: string]: unknown;
    }[];
  } & Payload;
  'WebMCP.toolsRemoved': {
    tools: {
      frameId: string;
      name: string;
      [key: string]: unknown;
    }[];
  } & Payload;
};
