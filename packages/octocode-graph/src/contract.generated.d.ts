// Generated from @octocodeai/config/tool-types.schema.json. The native engine validates the wire format.

export type GraphBuildInput = (GraphBuildInputQueries | GraphBuildInputCursor)
export type DefaultExcludes = boolean
export type GraphBuildOutput = (GraphBuildOutputResults | GraphBuildOutputError)
export type GraphBuildData = (GraphBuildDataGraph | GraphBuildDataError | GraphBuildDataProgress)
export type ErrorCode = ("invalidInput" | "invalidPattern" | "invalidGlob" | "notAFile" | "notADirectory" | "pathValidationFailed" | "languageRequired" | "languageMismatch" | "languageDirectoryRequired" | "invalidClassificationContext" | "invalidClassificationRequest" | "invalidPagination" | "notFound" | "scopeTooBroad" | "responseTooLarge" | "classificationContextTooLarge" | "classificationStateTooLarge" | "classificationOverBudget" | "commitMismatch" | "redirectDenied" | "workspaceRootInvalid" | "authentication" | "permissionDenied" | "outsideAllowedRoots" | "pathPolicyDenied" | "symlinkEscape" | "policy" | "persistentStorageDisabled" | "missingConfiguration" | "toolUnavailable" | "config" | "invalidClassificationConfiguration" | "credentialStoreUnavailable" | "contentSecurityLimit" | "securityValidationFailed" | "checkoutDirty" | "classificationQuotaExhausted" | "binaryFileUnsupported" | "fileTooLarge" | "largeSourceWindowOnly" | "symbolsUnsupported" | "languageUnsupported" | "capabilityUnavailable" | "serverUnavailable" | "unavailable" | "fileAccessFailed" | "fileReadFailed" | "scanFailed" | "gitFailed" | "gitUnavailable" | "classificationContextEmpty" | "classificationContextUnavailable" | "executionFailed" | "outputContractViolation" | "contract" | "response" | "runtime" | "unroutedTool" | "timeout" | "transport" | "server" | "serverCrashed" | "providerError" | "httpStatus" | "rateLimited" | "classificationRateLimited" | "classificationProviderUnavailable" | "classificationContextFailed" | "invalidClassificationResponse" | "decode" | "busy" | "duplicateRequest" | "cancelled" | "documentSyncFailed" | "requestFailed" | "responseSnapshotExpired" | "staleSnapshot" | "snapshotIncompatible" | "closed")
export type ErrorClass = ("correctInput" | "refused" | "unservable" | "transient" | "restart")
/**
 * @minItems 1
 */
export type RowHints = string[]
export type RelatedCall = (GraphBuildRelatedCall | GraphQueryRelatedCall | ClasifyRelatedCall | GhSearchRepoRelatedCall | GhSearchCodeRelatedCall | GhStructureRelatedCall | GhGetFileContentRelatedCall | GhSearchHistoryRelatedCall | GhGetHistoryItemRelatedCall | ArtifactSearchRelatedCall | GhCloneRepoRelatedCall | LocalSearchRelatedCall | StructureSearchRelatedCall | LocalFetchRelatedCall | LspSearchRelatedCall | SecurityCheckRelatedCall)
export type DefaultExcludesContinuationInput = boolean
export type GraphScopepathContinuationInput = string
export type GraphScopegraphContinuationInput = string
export type GraphScopeincludeProvenanceContinuationInput = boolean
export type GraphQueryStatsViewContinuationInput = ("summary" | "details")
export type GraphPagelimitContinuationInput = number
export type GraphReferencetarget = string
export type GraphReferencekindContinuationInput = ("file" | "symbol" | "package")
/**
 * @minItems 1
 * @maxItems 6
 */
export type GraphEdgeedgesContinuationInput = ("contains" | "imports" | "uses" | "calls" | "inherits" | "passes")[]
export type GraphEdgeconfidenceContinuationInput = ("high" | "medium" | "low")
export type ClassificationContext = string
export type ClasifyViewContinuationInput = ("summary" | "details")
export type KeptRepositories = ("exclude" | "include" | "only")
export type SortOrder = ("asc" | "desc")
/**
 * @minItems 1
 * @maxItems 100
 */
export type TextMatchTerms = string[]
export type RegexEngine = ("literal" | "rust" | "pcre2")
export type CaseMode = ("smart" | "sensitive" | "insensitive")
export type ArtifactSearchViewContinuationInput = ("summary" | "details")
export type StructureSearchView = ("paths" | "details")
export type TestCodeContinuationInput = ("include" | "exclude" | "only")
export type AstParser = ("typescript" | "tsx" | "javascript" | "python" | "go" | "rust" | "java" | "c" | "asm" | "scala" | "cpp" | "cuda" | "csharp" | "bash" | "php" | "kotlin" | "powershell")
export type ARSyntax = string
export type SecurityCheckViewContinuationInput = ("summary" | "details")
export type PartialReason = ("filesSkipped" | "filesUnevaluated" | "parseRecovered" | "fileTooLarge" | "deadline" | "scanBudget" | "walkWindow" | "walkDeadline" | "cancelled" | "binaryQuit" | "securitySelectedViewSizeLimit" | "regexMatchLimit" | "languageServerIndexing" | "diagnosticsNotPublished" | "serverUnanswered" | "serverUnhealthy" | "hierarchyCandidateLimit" | "hierarchyNodeLimit" | "hierarchyFanOutLimit" | "hierarchyParentUnanchored" | "callHierarchyExpansionFailed" | "typeHierarchyExpansionFailed" | "heritageUnread" | "scanOnlyImplementations" | "workspaceSymbolCoverageUnknown" | "workspaceSymbolOneProject" | "locationsWithheld" | "definitionHopFailed" | "documentAnalysisErrors" | "includeOutsidePackage" | "buildScriptsOff" | "cfgGatedFiles" | "cfgNegatedFeatures" | "sharedModuleFile" | "dynamicDispatch" | "importUnresolved" | "inferredProject" | "noCompileDatabase" | "noProject" | "importerScanCapped" | "importerScanFailed" | "importerRequestFailed" | "aliasRecoveryFailed" | "anchorLineError" | "declarationClipped" | "sourceFailed" | "providerResultCap" | "providerIncompleteResults" | "providerResultsShifted" | "providerContentsLimit" | "providerFileLimit" | "providerCommitListLimit" | "providerBatchLimit" | "partialTreeFailures" | "materializeDepth" | "materializeIncomplete" | "patchUnavailable" | "sectionUnreachable" | "contextClipped" | "closingReferenceLimit" | "callSitesUnresolved" | "hitLinesNotListed")
export type RowStatus = ("empty" | "error" | "outOfRange")
export type GraphQueryInput = (GraphQueryInputQueries | GraphQueryInputCursor)
export type GraphQueryQuery = (GraphQueryStats | GraphQueryFind | GraphQueryCandidates | GraphQueryNode | GraphQuerySymbols | GraphQueryTraversal | GraphQueryGroupedTraversal | GraphQueryPath | GraphQueryCycles | GraphQueryHubs | GraphQueryMap | GraphQueryCochange | GraphQueryDiagnostics | GraphQueryWitnesses | GraphQueryUnresolved | GraphQueryStale | GraphQueryIssues | GraphQueryImpact | GraphQueryDrift)
export type GraphScopepath = string
export type GraphScopegraph = string
export type GraphScopeincludeProvenance = boolean
export type GraphQueryStatsView = ("summary" | "details")
export type GraphPagelimit = number
export type GraphPageoffset = number
export type GraphPagepage = number
export type GraphReferencekind = ("file" | "symbol" | "package")
/**
 * @minItems 1
 * @maxItems 6
 */
export type GraphEdgeedges = ("contains" | "imports" | "uses" | "calls" | "inherits" | "passes")[]
export type GraphEdgeconfidence = ("high" | "medium" | "low")
export type GraphQueryImpact = (GraphQueryImpactTarget | GraphQueryImpactChanged | GraphQueryImpactSince)
export type GraphQueryOutput = (GraphQueryOutputResults | GraphQueryOutputError)
export type GraphQueryData = ({
error?: string
commitSha?: string
errorCode?: ErrorCode
errorClass?: ErrorClass
httpStatus?: number
retryable?: boolean
ssoUrl?: string
observedAt?: string
redacted?: boolean
rateLimit?: {
resource?: string
remaining?: number
resetEpochSeconds?: number
retryAfterSeconds?: number
}
hints?: RowHints
related?: RelatedCall[]
warnings?: string[]
next?: GraphQueryNext
pagination?: OutputPagination
isPartial?: boolean
terminalLimit?: boolean
partialReasons?: PartialReason[]
coverage?: {
language?: string
linkage?: {
linked: number
eligible: number
excluded: number
sites: number
ratio: (number | null)
population: "syntax-call-sites"
}
basis: ("syntax" | "syntax+scip")
callExtraction: ("supported" | "unsupported" | "notAssessed")
warning?: string
}
sourceEvidence?: OutputSourceEvidence
graph?: {
id: string
root?: string
createdAt?: string
partialReasons?: PartialReason[]
}
operation?: string
rows?: (OutputGraphImpactRow | OutputGraphResultRow | string)[]
freshness?: {
fresh: boolean
analysisCurrent: boolean
}
argumentCoverage?: {
scope: "snapshot"
population: "syntax-argument-slots"
byLanguage: {
[k: string]: {
extraction: "supported"
/**
 * @minItems 1
 */
referenceForms: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")[]
counts?: {
sites: number
groups: number
slots: number
directReferences: number
nonReferenceValues: number
unsupportedSlots: number
unsupportedGroups: number
}
} | {
extraction: ("unsupported" | "notAssessed")
}
}
}
linkage?: {
linked: number
eligible: number
excluded: number
sites: number
ratio: (number | null)
population: "syntax-call-sites"
}
linkageByLanguage?: {
[k: string]: {
linked: number
eligible: number
excluded: number
sites: number
ratio: (number | null)
population: "syntax-call-sites"
}
}
extraction?: {
parsedFiles: number
reusedFiles: number
resumedFiles?: number
checkpointedFiles?: number
spilledBytes?: number
memoryOnlyFiles?: number
maxSpillBytes?: number
maxMemoryOnlyBytes?: number
}
counts?: {
[k: string]: unknown
}
scan?: {
[k: string]: unknown
}
imports?: {
[k: string]: unknown
}
calls?: {
[k: string]: unknown
}
diagnostics?: {
total: number
byCode?: {
[k: string]: number
}
}
octocodeVersion?: string
languages?: GraphLanguageStat[]
callConfidence?: ("high" | "medium" | "low")
confidence?: ("high" | "medium" | "low")
kind?: string
edge?: string
depth?: number
language?: string
testEdges?: string
from?: string
to?: string
node?: OutputGraphNodeEvidence
target?: OutputGraphNodeEvidence
edges?: string[]
summary?: {
targetCommits?: number
filesAdded?: number
filesRemoved?: number
filesChanged?: number
cyclesAdded?: number
cyclesResolved?: number
staticToDynamic?: number
dynamicToStatic?: number
relationsAdded?: number
relationsRemoved?: number
nodes?: number
edges?: number
changed?: string[]
configChanges?: GraphConfigChange[]
affectedEntrypoints?: number
testsToRun?: number
testFunctions?: number
components?: string[]
unmapped?: number
notes?: GraphNote[]
unlinkedPathImports?: GraphUnlinkedImport[]
precision?: ("symbol" | "file")
allAffected?: boolean
byDepth?: {
[k: string]: number
}
depthLimited?: boolean
maxDepth?: number
since?: string
reason?: string
byDetector?: {
[k: string]: number
}
entrypoints?: {
[k: string]: unknown
}
fileRoles?: {
[k: string]: number
}
health?: {
[k: string]: unknown
}
method?: string
minTier?: number
hiddenBelowTier?: number
[k: string]: unknown
}
baseline?: ({
id: string
root?: string
createdAt?: string
partialReasons?: PartialReason[]
} | {
graph?: string
new?: number
existing?: number
resolved?: number
resolvedFindings?: GraphResolvedFinding[]
})
rankBy?: string
found?: boolean
around?: string[]
hops?: GraphPathHop[]
interpretation?: {
kind: "candidate"
conditionCompatibility: "notAssessed"
execution: "notObserved"
}
checked?: number
fresh?: boolean
analysisCurrent?: boolean
reingest?: RelatedCall
list?: string
cycle?: string
candidates?: (OutputGraphNodeEvidence | string)[]
[k: string]: unknown
} & ({
graph: {
id: string
root?: string
createdAt?: string
partialReasons?: PartialReason[]
}
[k: string]: unknown
} | {
error: string
[k: string]: unknown
}) & ({
operation?: ("stats" | "find" | "candidates" | "node" | "symbols" | "deps" | "dependents" | "callers" | "callees" | "walk" | "path" | "cycles" | "hubs" | "map" | "diagnostics" | "stale" | "issues" | "impact" | "drift" | "cochange")
[k: string]: unknown
} | {
operation: "witnesses"
rows?: (({
id?: string
from?: string
path?: string
line: (number | null)
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
to: string
via: string
confidence: ("high" | "medium" | "low")
test?: boolean
edge: ("contains" | "imports" | "uses" | "calls" | "inherits")
importKind?: string
load?: ("eager" | "deferred" | "type" | "compile" | "data" | "unknown")
} | {
id?: string
from?: string
path?: string
line: (number | null)
sourceDigest: string
sourceRange: null
sourceOrigin: null
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
to: string
via: string
confidence: ("high" | "medium" | "low")
test?: boolean
edge: ("contains" | "imports" | "uses" | "calls" | "inherits")
importKind?: string
load?: ("eager" | "deferred" | "type" | "compile" | "data" | "unknown")
} | {
id?: string
from?: string
path?: string
line: (number | null)
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
to: string
via: string
confidence: ("high" | "medium" | "low")
test?: boolean
edge: ("contains" | "imports" | "uses" | "calls" | "inherits")
importKind?: string
load?: ("eager" | "deferred" | "type" | "compile" | "data" | "unknown")
column?: number
endLine?: number
endColumn?: number
sourceRange?: OutputSourceByteRange
parseAssessment?: OutputParseAssessment
}) | {
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
to: string
via: string
confidence: ("high" | "medium" | "low")
test?: boolean
recipient: {
occurrenceId: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
}
parseAssessment: OutputParseAssessment
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
selectionByteRange: OutputSourceByteRange
selectionOrigin: OutputGraphSourceOrigin
edge: "passes"
} | {
id?: string
from?: string
path?: string
line: number
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
to: string
via: string
confidence: ("high" | "medium" | "low")
test?: boolean
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
edge: "passes"
column?: number
endLine?: number
endColumn?: number
sourceRange?: OutputSourceByteRange
parseAssessment?: OutputParseAssessment
})[]
filteredByConfidence?: number
[k: string]: unknown
} | {
operation: "unresolved"
rows?: (({
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
targetName: string
receiverType?: string
edge: "calls"
reason: ("external-package" | "not-declared-in-repo" | "type-qualified-unmatched" | "member-unknown-receiver-in-repo" | "ambiguous" | "arity-mismatch" | "other" | "local-binding" | "recovered-declaration")
candidates?: string[]
} | {
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: null
sourceOrigin: null
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
targetName: string
receiverType?: string
edge: "calls"
reason: ("external-package" | "not-declared-in-repo" | "type-qualified-unmatched" | "member-unknown-receiver-in-repo" | "ambiguous" | "arity-mismatch" | "other" | "local-binding" | "recovered-declaration")
candidates?: string[]
} | {
id?: string
from?: string
path?: string
line: number
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
targetName: string
receiverType?: string
edge: "calls"
reason: ("external-package" | "not-declared-in-repo" | "type-qualified-unmatched" | "member-unknown-receiver-in-repo" | "ambiguous" | "arity-mismatch" | "other" | "local-binding" | "recovered-declaration")
candidates?: string[]
column?: number
endLine?: number
endColumn?: number
sourceRange?: OutputSourceByteRange
parseAssessment?: OutputParseAssessment
}) | ({
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
targetName: string
edge: "calls"
reason: ("constructor-target-unavailable" | "constructor-binding-not-assessed" | "unsupported-constructor-form")
} | {
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: null
sourceOrigin: null
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
targetName: string
edge: "calls"
reason: ("constructor-target-unavailable" | "constructor-binding-not-assessed" | "unsupported-constructor-form")
} | {
id?: string
from?: string
path?: string
line: number
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
targetName: string
edge: "calls"
reason: ("constructor-target-unavailable" | "constructor-binding-not-assessed" | "unsupported-constructor-form")
column?: number
endLine?: number
endColumn?: number
sourceRange?: OutputSourceByteRange
parseAssessment?: OutputParseAssessment
}) | {
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
recipient: {
occurrenceId: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
}
parseAssessment: OutputParseAssessment
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
selectionByteRange: OutputSourceByteRange
selectionOrigin: OutputGraphSourceOrigin
edge: "passes"
reason: ("external-package" | "not-declared-in-repo" | "type-qualified-unmatched" | "member-unknown-receiver-in-repo" | "ambiguous" | "arity-mismatch" | "other")
candidates?: string[]
} | {
id?: string
from?: string
path?: string
line: number
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
edge: "passes"
reason: ("external-package" | "not-declared-in-repo" | "type-qualified-unmatched" | "member-unknown-receiver-in-repo" | "ambiguous" | "arity-mismatch" | "other")
candidates?: string[]
column?: number
endLine?: number
endColumn?: number
sourceRange?: OutputSourceByteRange
parseAssessment?: OutputParseAssessment
} | {
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
recipient: {
occurrenceId: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
}
parseAssessment: OutputParseAssessment
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
selectionByteRange: OutputSourceByteRange
selectionOrigin: OutputGraphSourceOrigin
edge: "passes"
reason: "recovered-occurrence"
} | {
id?: string
from?: string
path?: string
line: number
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
edge: "passes"
reason: "recovered-occurrence"
column?: number
endLine?: number
endColumn?: number
sourceRange?: OutputSourceByteRange
parseAssessment?: OutputParseAssessment
} | {
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
recipient: {
occurrenceId: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
}
parseAssessment: OutputParseAssessment
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
selectionByteRange: OutputSourceByteRange
selectionOrigin: OutputGraphSourceOrigin
edge: "passes"
reason: "recovered-occurrence"
bindingSourceRange: OutputSourceByteRange
bindingOrigin: OutputGraphSourceOrigin
} | {
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
recipient: {
occurrenceId: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
}
parseAssessment: OutputParseAssessment
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
selectionByteRange: OutputSourceByteRange
selectionOrigin: OutputGraphSourceOrigin
edge: "passes"
reason: "scope-not-assessed"
} | {
id?: string
from?: string
path?: string
line: number
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
edge: "passes"
reason: "scope-not-assessed"
column?: number
endLine?: number
endColumn?: number
sourceRange?: OutputSourceByteRange
parseAssessment?: OutputParseAssessment
} | {
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
recipient: {
occurrenceId: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
}
parseAssessment: OutputParseAssessment
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
selectionByteRange: OutputSourceByteRange
selectionOrigin: OutputGraphSourceOrigin
edge: "passes"
reason: "binding-unrepresented"
bindingSourceRange: OutputSourceByteRange
bindingOrigin: OutputGraphSourceOrigin
} | {
id?: string
from?: string
path?: string
line: number
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
argument: {
groupIndex: number
index: number
label?: string
form: ("identifier" | "qualified" | "member" | "addressOf" | "borrow" | "methodReference")
}
targetName: string
edge: "passes"
reason: "binding-unrepresented"
column?: number
endLine?: number
endColumn?: number
sourceRange?: OutputSourceByteRange
parseAssessment?: OutputParseAssessment
} | {
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
recipient: {
occurrenceId: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
}
parseAssessment: OutputParseAssessment
construct: string
argument: {
groupIndex: number
index: number
label?: string
form: "unsupported"
}
reason: "unsupported-argument-form"
edge: "passes"
} | {
id?: string
from?: string
path?: string
line: number
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
construct: string
argument: {
groupIndex: number
index: number
label?: string
form: "unsupported"
}
reason: "unsupported-argument-form"
edge: "passes"
column?: number
endLine?: number
endColumn?: number
sourceRange?: OutputSourceByteRange
parseAssessment?: OutputParseAssessment
} | {
id?: string
from?: string
path?: string
line: number
sourceDigest: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
recipient: {
occurrenceId: string
sourceRange: OutputSourceByteRange
sourceOrigin: OutputGraphSourceOrigin
}
parseAssessment: OutputParseAssessment
construct: string
argument: {
groupIndex: number
form: "unsupportedGroup"
}
reason: "unsupported-argument-group"
edge: "passes"
} | {
id?: string
from?: string
path?: string
line: number
derivation?: {
rule: string
version: string
}
evidence?: "syntax"
construct: string
argument: {
groupIndex: number
form: "unsupportedGroup"
}
reason: "unsupported-argument-group"
edge: "passes"
column?: number
endLine?: number
endColumn?: number
sourceRange?: OutputSourceByteRange
parseAssessment?: OutputParseAssessment
})[]
[k: string]: unknown
}))
export type OutputSourceSnapshot = ({
id: string
path: string
digest: string
byteLength: number
encoding: "utf8"
bomBytes: (0 | 3)
} | {
id: string
path: string
digest: string
byteLength: number
encoding: "latin1"
bomBytes: (0 | 3)
} | {
id: string
path: string
digest: string
byteLength: number
encoding: "lossy"
bomBytes: (0 | 3)
} | {
id: string
path: string
digest: string
byteLength: number
encoding: "utf16le"
bomBytes: 2
} | {
id: string
path: string
digest: string
byteLength: number
encoding: "utf16be"
bomBytes: 2
})
export type AnalysisOperation = ("structuralSearch" | "syntaxTree" | "signatureOutline" | "declarations" | "graphFacts")
export type OutputGraphSourceOrigin = (OutputSourceOrigin | "identity")
export type OutputOriginBranch = ({
kind: "copied"
origin: OutputOriginalSourceRange
} | {
kind: "transcoded"
origin: OutputOriginalSourceRange
} | {
kind: "derived"
/**
 * @minItems 1
 */
contributors: OutputSourceContribution[]
} | {
kind: "unmapped"
reason: OutputUnmappedReason
})
export type OutputSourceContribution = ({
kind: "source"
origin: OutputOriginalSourceRange
} | {
kind: "unmapped"
reason: OutputUnmappedReason
})
export type OutputUnmappedReason = ("synthetic" | "rawSourceUnavailable" | "mappingUnavailable")
export type OutputParseAssessment = ({
status: "parsed"
scope: ("occurrence" | "declaration" | "enclosingDeclaration" | "document")
range?: {
start: {
line: number
character: number
}
end: {
line: number
character: number
}
}
} | {
status: "recovered"
scope: ("occurrence" | "declaration" | "enclosingDeclaration" | "document")
reason: "syntaxRecovery"
range?: {
start: {
line: number
character: number
}
end: {
line: number
character: number
}
}
} | {
status: "notAssessed"
scope?: ("occurrence" | "declaration" | "enclosingDeclaration" | "document")
reason: "assessmentUnavailable"
})
export type OutputTestIdentity = ({
framework: "googletest"
suite: string
name?: string
parameterized?: boolean
kind?: "declaration"
} | {
framework: "rust"
name?: string
parameterized?: false
kind?: "declaration"
})
export type GraphWitnessHop = (GraphImport | {
from: string
to: string
via: GraphImport
})
export type GraphFindingSite = ({
path: string
line?: number
} | {
from: string
to: string
line: (number | null)
} | {
message: string
lines?: number[]
})
export type GraphMention = (string | {
path: string
line: number
} | {
id: number
sourceOrigin: OutputGraphSourceOrigin
})
export type GraphNote = (string | {
detector?: string
detectors?: string[]
skipped?: string
filter?: string
explanation?: string
shared?: {
[k: string]: unknown
}
evaluated?: {
[k: string]: unknown
}
})

export interface GraphContract {
GraphBuildInput: GraphBuildInput
GraphBuildOutput: GraphBuildOutput
GraphQueryInput: GraphQueryInput
GraphQueryOutput: GraphQueryOutput
}
export interface GraphBuildInputQueries {
/**
 * @minItems 1
 * @maxItems 1
 */
queries: GraphBuildQuery[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
export interface GraphBuildQuery {
path?: string
/**
 * @maxItems 100
 */
exclude?: string[]
defaultExcludes?: DefaultExcludes
includeIgnored?: boolean
includeHidden?: boolean
keep?: number
refresh?: boolean
parserGlobs?: AstParserGlobs
}
export interface AstParserGlobs {
/**
 * @minItems 1
 * @maxItems 100
 */
[k: string]: string[]
}
export interface GraphBuildInputCursor {
cursor: string
mainGoal?: string
reasoning?: string
}
export interface GraphBuildOutputResults {
warnings?: string[]
oversized?: true
next?: GraphBuildContinueCall
expiresAt?: string
replayed?: true
results: {
index: number
meta?: {
evidence: {
kind: ("exact" | "lexical" | "structural" | "syntactic" | "semantic" | "provider")
confidence: ("low" | "medium" | "high")
[k: string]: unknown
}
diagnostics?: {
codes?: string[]
hints?: string[]
partial?: boolean
[k: string]: unknown
}
[k: string]: unknown
}
data: GraphBuildData
status?: RowStatus
rowPart?: {
part: number
of: number
continues?: {
array: string
index: number
}
text?: string
}
[k: string]: unknown
}[]
shared?: {
data: {
owner?: string
repo?: string
remote?: string
ref?: string
commitSha?: string
upstream?: string
worktree?: string
root?: string
workspaceRoot?: string
lsp?: {
[k: string]: unknown
}
partialReasons?: PartialReason[]
coverage?: {
[k: string]: unknown
}
}
}
hints?: RowHints
related?: RelatedCall[]
error?: {
[k: string]: unknown
}
errorCode?: {
[k: string]: unknown
}
errorClass?: {
[k: string]: unknown
}
details?: {
[k: string]: unknown
}
}
export interface GraphBuildContinueCall {
kind?: "continue"
tool: "graphBuild"
input: {
cursor: string
mainGoal?: string
reasoning?: string
}
}
export interface GraphBuildDataGraph {
error?: string
commitSha?: string
errorCode?: ErrorCode
errorClass?: ErrorClass
httpStatus?: number
retryable?: boolean
ssoUrl?: string
observedAt?: string
redacted?: boolean
rateLimit?: {
resource?: string
remaining?: number
resetEpochSeconds?: number
retryAfterSeconds?: number
}
hints?: RowHints
related?: RelatedCall[]
warnings?: string[]
next?: GraphBuildNext
pagination?: OutputPagination
isPartial?: boolean
terminalLimit?: boolean
partialReasons?: PartialReason[]
coverage?: Coverage
graph: string
root?: string
counts?: {
[k: string]: unknown
}
linkage?: {
linked: number
eligible: number
excluded: number
sites: number
ratio: (number | null)
population: "syntax-call-sites"
}
scan?: {
[k: string]: unknown
}
calls?: {
[k: string]: unknown
}
diagnostics?: {
[k: string]: unknown
}
skippedPaths?: SkippedPaths
pruned?: string[]
unfinishedJobBytes?: number
progress?: {
committedFiles: number
remainingFiles: number
}
scip?: ("indexed" | "failed")
reused?: true
[k: string]: unknown
}
export interface GraphBuildRelatedCall {
kind?: "related"
tool: "graphBuild"
input: {
/**
 * @minItems 1
 * @maxItems 1
 */
queries: {
path?: string
/**
 * @maxItems 100
 */
exclude?: string[]
defaultExcludes?: DefaultExcludesContinuationInput
includeIgnored?: boolean
includeHidden?: boolean
keep?: number
refresh?: boolean
parserGlobs?: AstParserGlobsContinuationInput
}[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface AstParserGlobsContinuationInput {
/**
 * @minItems 1
 * @maxItems 100
 */
[k: string]: string[]
}
export interface GraphQueryRelatedCall {
kind?: "related"
tool: "graphQuery"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
operation: "stats"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
view?: GraphQueryStatsViewContinuationInput
} | {
operation: "find"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
kind?: ("file" | "symbol" | "package")
target?: string
} | {
operation: "candidates"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
target: GraphReferencetarget
kind?: GraphReferencekindContinuationInput
limit?: GraphPagelimitContinuationInput
} | {
operation: "node"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
target: GraphReferencetarget
kind?: GraphReferencekindContinuationInput
} | {
operation: "symbols"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
target?: (string | string[])
kind?: ("file" | "symbol" | "package")
limit?: GraphPagelimitContinuationInput
} | {
operation: ("deps" | "dependents" | "callers" | "callees" | "walk")
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
target: GraphReferencetarget
kind?: GraphReferencekindContinuationInput
edges?: GraphEdgeedgesContinuationInput
confidence?: GraphEdgeconfidenceContinuationInput
limit?: GraphPagelimitContinuationInput
direction?: ("out" | "in" | "both")
depth?: number
} | {
operation: ("deps" | "dependents" | "callers")
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
target: GraphReferencetarget
kind?: GraphReferencekindContinuationInput
edges?: GraphEdgeedgesContinuationInput
confidence?: GraphEdgeconfidenceContinuationInput
limit?: GraphPagelimitContinuationInput
direction?: ("out" | "in" | "both")
depth?: number
view: ("files" | "modules")
} | {
operation: "path"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
target: GraphReferencetarget
kind?: GraphReferencekindContinuationInput
edges?: GraphEdgeedgesContinuationInput
confidence?: GraphEdgeconfidenceContinuationInput
to: string
direction?: ("out" | "in" | "both")
} | {
operation: "cycles"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
edges?: GraphEdgeedgesContinuationInput
confidence?: GraphEdgeconfidenceContinuationInput
limit?: GraphPagelimitContinuationInput
} | {
operation: "hubs"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
edges?: GraphEdgeedgesContinuationInput
confidence?: GraphEdgeconfidenceContinuationInput
limit?: GraphPagelimitContinuationInput
kind?: ("file" | "symbol" | "package")
direction?: ("in" | "out")
rankBy?: ("degree" | "pageRank")
} | {
operation: "map"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
target?: (string | string[])
} | {
operation: "cochange"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
target: string
} | {
operation: "diagnostics"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
target?: string
} | {
operation: "witnesses"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
edges?: GraphEdgeedgesContinuationInput
confidence?: GraphEdgeconfidenceContinuationInput
target?: (string | string[])
to?: string
symbolName?: string
} | {
operation: "unresolved"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
target?: (string | string[])
edges?: GraphEdgeedgesContinuationInput
symbolName?: string
/**
 * @minItems 1
 * @maxItems 17
 */
reasons?: ("external-package" | "not-declared-in-repo" | "type-qualified-unmatched" | "member-unknown-receiver-in-repo" | "ambiguous" | "arity-mismatch" | "other" | "local-binding" | "recovered-declaration" | "constructor-target-unavailable" | "constructor-binding-not-assessed" | "unsupported-constructor-form" | "recovered-occurrence" | "scope-not-assessed" | "binding-unrepresented" | "unsupported-argument-form" | "unsupported-argument-group")[]
} | {
operation: "stale"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
} | {
operation: "issues"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
/**
 * @minItems 1
 * @maxItems 11
 */
detectors?: ("cycle" | "dir-cycle" | "unreachable-file" | "test-only" | "unused-export" | "export-only-local" | "undeclared-dependency" | "boundary-violation" | "unresolved-import" | "critical-file" | "single-point-of-failure")[]
/**
 * @minItems 1
 * @maxItems 100
 */
entries?: string[]
baseline?: string
minScore?: number
minTier?: (100 | 90 | 60)
} | ({
operation: "impact"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
kind?: ("file" | "symbol" | "package")
target: string
/**
 * @minItems 1
 * @maxItems 100
 */
changed?: string[]
since?: string
depth?: number
confidence?: ("high" | "medium" | "low")
} | {
operation: "impact"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
kind?: ("file" | "symbol" | "package")
/**
 * @minItems 1
 * @maxItems 100
 */
changed: string[]
since?: string
depth?: number
confidence?: ("high" | "medium" | "low")
} | {
operation: "impact"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
kind?: ("file" | "symbol" | "package")
since: string
depth?: number
confidence?: ("high" | "medium" | "low")
}) | {
operation: "drift"
path?: GraphScopepathContinuationInput
graph?: GraphScopegraphContinuationInput
includeProvenance?: GraphScopeincludeProvenanceContinuationInput
limit?: GraphPagelimitContinuationInput
baseline: string
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface ClasifyRelatedCall {
kind?: "related"
tool: "clasify"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: (({
background?: ClassificationContext
model?: string
longContext?: boolean
view?: ClasifyViewContinuationInput
assets?: {
[k: string]: {
source: ({
tool: "localFetch"
query: {
path: string
}
} | {
tool: "ghGetFileContent"
query: {
owner: string
repo: string
path: string
ref?: string
}
} | {
url: string
})
}
}
operation: "evaluate"
preview?: boolean
questions?: ClasifyQuestions
/**
 * @minItems 1
 * @maxItems 100
 */
predicates?: string[]
maxRequests?: number
content: (string | {
[k: string]: unknown
} | unknown[])
each?: boolean
} | {
background?: ClassificationContext
model?: string
longContext?: boolean
view?: ClasifyViewContinuationInput
assets?: {
[k: string]: {
source: ({
tool: "localFetch"
query: {
path: string
}
} | {
tool: "ghGetFileContent"
query: {
owner: string
repo: string
path: string
ref?: string
}
} | {
url: string
})
}
}
operation: "evaluate"
preview?: boolean
questions?: ClasifyQuestions
/**
 * @minItems 1
 * @maxItems 100
 */
predicates?: string[]
maxRequests?: number
each?: boolean
source: ({
tool: "localFetch"
query: {
path: string
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
}
} | {
tool: "ghGetFileContent"
query: {
owner: string
repo: string
path: string
ref?: string
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
}
} | {
url: string
} | {
tool: ("localSearch" | "structureSearch" | "lspSearch" | "ghSearchCode" | "ghSearchRepo" | "ghSearchHistory" | "ghGetHistoryItem" | "artifactSearch")
query: {
[k: string]: unknown
}
})
collapse?: boolean
} | {
background?: ClassificationContext
model?: string
longContext?: boolean
view?: ClasifyViewContinuationInput
assets?: {
[k: string]: {
source: ({
tool: "localFetch"
query: {
path: string
}
} | {
tool: "ghGetFileContent"
query: {
owner: string
repo: string
path: string
ref?: string
}
} | {
url: string
})
}
}
operation: "evaluate"
preview?: boolean
questions?: ClasifyQuestions
/**
 * @minItems 1
 * @maxItems 100
 */
predicates?: string[]
maxRequests?: number
resources: {
[k: string]: {
tool: "localFetch"
query: {
path: string
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRange[]
}
} | {
tool: "ghGetFileContent"
query: {
owner: string
repo: string
path: string
ref?: string
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRange[]
}
} | {
url: string
}
}
}) | {
operation: "models"
preview?: boolean
} | {
operation: "sections"
preview?: boolean
resources: {
[k: string]: {
tool: "localFetch"
query: {
path: string
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRange[]
}
} | {
tool: "ghGetFileContent"
query: {
owner: string
repo: string
path: string
ref?: string
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRange[]
}
} | {
url: string
}
}
maxRequests?: number
background?: ClassificationContext
questions: {
[k: string]: {
type: "noul"
instructions?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
criteria?: ({
true?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
false?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
} | null)
} | {
type: "choice"
instructions?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
criteria: {
[k: string]: string | {
[k: string]: unknown
} | unknown[] | null
}
} | {
type: "score"
instructions?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
/**
 * @minItems 2
 * @maxItems 10
 */
criteria: (string | {
[k: string]: unknown
} | unknown[])[]
}
}
model?: string
longContext?: boolean
view?: ClasifyViewContinuationInput
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface ClasifyQuestions {
[k: string]: {
type: "noul"
instructions?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
criteria?: ({
true?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
false?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
} | null)
} | {
type: "choice"
instructions?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
criteria: {
[k: string]: string | {
[k: string]: unknown
} | unknown[] | null
}
} | {
type: "score"
instructions?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
/**
 * @minItems 2
 * @maxItems 10
 */
criteria: (string | {
[k: string]: unknown
} | unknown[])[]
} | {
type: "box"
instructions?: ((string | {
[k: string]: unknown
} | unknown[]) | null)
}
}
export interface SourceLineRangeContinuationInput {
startLine: number
endLine?: number
}
export interface SourceLineRange {
startLine: number
endLine?: number
}
export interface GhSearchRepoRelatedCall {
kind?: "related"
tool: "ghSearchRepo"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
operation: "search"
owner?: string
repo?: string
/**
 * @minItems 1
 * @maxItems 100
 */
keywords?: string[]
/**
 * @minItems 1
 * @maxItems 4
 */
matchIn?: ("name" | "description" | "readme" | "topics")[]
filters?: {
/**
 * @minItems 1
 * @maxItems 100
 */
topics?: string[]
language?: string
stars?: NumericRangeContinuationInput
createdAt?: DateRangeContinuationInput
pushedAt?: DateRangeContinuationInput
license?: string
archive?: KeptRepositories
fork?: KeptRepositories
forks?: NumericRangeContinuationInput
sizeKiB?: NumericRangeContinuationInput
goodFirstIssueCount?: NumericRangeContinuationInput
helpWantedIssueCount?: NumericRangeContinuationInput
visibility?: ("public" | "private" | "internal")
isSponsorable?: true
}
sort?: ({
by?: "relevance"
order?: "desc"
} | {
by: ("stars" | "forks" | "helpWantedIssueCount" | "pushedAt")
order?: SortOrder
})
/**
 * @minItems 1
 * @maxItems 18
 */
fields?: ("owner" | "repo" | "stars" | "forks" | "pushedAt" | "createdAt" | "updatedAt" | "homepage" | "openIssuesCount" | "sizeKiB" | "archived" | "fork" | "visibility" | "description" | "language" | "defaultBranch" | "license" | "topics")[]
limit?: number
} | {
operation: "list"
owner: string
filters?: {
archive?: KeptRepositories
}
sort?: {
by?: "pushedAt"
order?: SortOrder
}
/**
 * @minItems 1
 * @maxItems 18
 */
fields?: ("owner" | "repo" | "stars" | "forks" | "pushedAt" | "createdAt" | "updatedAt" | "homepage" | "openIssuesCount" | "sizeKiB" | "archived" | "fork" | "visibility" | "description" | "language" | "defaultBranch" | "license" | "topics")[]
limit?: number
} | {
operation: "get"
owner: string
repo: string
/**
 * @minItems 1
 * @maxItems 18
 */
fields?: ("owner" | "repo" | "stars" | "forks" | "pushedAt" | "createdAt" | "updatedAt" | "homepage" | "openIssuesCount" | "sizeKiB" | "archived" | "fork" | "visibility" | "description" | "language" | "defaultBranch" | "license" | "topics")[]
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface NumericRangeContinuationInput {
min?: number
max?: number
}
export interface DateRangeContinuationInput {
from?: string
to?: string
}
export interface GhSearchCodeRelatedCall {
kind?: "related"
tool: "ghSearchCode"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: {
owner: string
repo?: string
ref?: string
/**
 * @minItems 1
 * @maxItems 100
 */
keywords?: string[]
/**
 * @minItems 1
 * @maxItems 100
 */
matchString?: string[]
/**
 * @minItems 1
 * @maxItems 100
 */
extensions?: string[]
nameContains?: string
path?: string
pathRegex?: string
/**
 * @maxItems 100
 */
include?: string[]
/**
 * @maxItems 100
 */
exclude?: string[]
testCode?: ("include" | "exclude" | "only")
/**
 * @minItems 1
 * @maxItems 2
 */
matchIn?: ("content" | "path")[]
contextLines?: {
before?: number
after?: number
}
/**
 * @minItems 1
 * @maxItems 3
 */
fields?: ("path" | "matches" | "matchedLines")[]
limit?: number
}[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface GhStructureRelatedCall {
kind?: "related"
tool: "ghStructure"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
operation?: "tree"
owner: string
repo: string
ref?: string
path?: string
maxDepth?: number
pathRegex?: string
/**
 * @minItems 1
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 100
 */
exclude?: string[]
testCode?: ("include" | "exclude" | "only")
materialize?: boolean
sort?: ({
by?: "path"
order?: SortOrder
} | {
by: "bytes"
order?: SortOrder
})
limit?: number
} | {
operation: "refs"
owner: string
repo: string
ref?: string
/**
 * @minItems 1
 * @maxItems 2
 */
refKinds?: ("tags" | "branches")[]
limit?: number
} | {
operation: "languages"
owner: string
repo: string
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface GhGetFileContentRelatedCall {
kind?: "related"
tool: "ghGetFileContent"
input: ({
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
owner: string
repo: string
ref?: string
path: string
view?: "content"
} | {
owner: string
repo: string
ref?: string
path: string
view?: "content"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
owner: string
repo: string
ref?: string
path: string
view?: "content"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
owner: string
repo: string
ref?: string
path: string
view: "compact"
} | {
owner: string
repo: string
ref?: string
path: string
view: "compact"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
owner: string
repo: string
ref?: string
path: string
view: "compact"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
owner: string
repo: string
ref?: string
path: string
view: "auto"
} | {
owner: string
repo: string
ref?: string
path: string
view: "auto"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
owner: string
repo: string
ref?: string
path: string
view: "auto"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
owner: string
repo: string
ref?: string
path: string
view: "symbols"
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
} | {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
ref?: string
path: string
view?: "content"
} | {
ref?: string
path: string
view?: "content"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
ref?: string
path: string
view?: "content"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
ref?: string
path: string
view: "compact"
} | {
ref?: string
path: string
view: "compact"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
ref?: string
path: string
view: "compact"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
ref?: string
path: string
view: "auto"
} | {
ref?: string
path: string
view: "auto"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
ref?: string
path: string
view: "auto"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
ref?: string
path: string
view: "symbols"
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
owner: string
repo: string
} | {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
path: string
view?: "content"
} | {
path: string
view?: "content"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
path: string
view?: "content"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
path: string
view: "compact"
} | {
path: string
view: "compact"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
path: string
view: "compact"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
path: string
view: "auto"
} | {
path: string
view: "auto"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
path: string
view: "auto"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
path: string
view: "symbols"
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
owner: string
repo: string
ref: string
})
}
export interface GhSearchHistoryRelatedCall {
kind?: "related"
tool: "ghSearchHistory"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
operation: "pullRequest"
/**
 * @minItems 1
 * @maxItems 100
 */
keywords?: string[]
limit?: number
/**
 * @minItems 1
 * @maxItems 16
 */
fields?: ("number" | "owner" | "repo" | "title" | "state" | "author" | "baseRef" | "createdAt" | "updatedAt" | "mergedAt" | "labels" | "commentsCount" | "totalCommentsCount" | "reactionCount" | "body" | "mergeCommitSha")[]
owner?: string
repo?: string
filters?: {
state?: ("open" | "closed")
createdAt?: DateRangeContinuationInput
updatedAt?: DateRangeContinuationInput
closedAt?: DateRangeContinuationInput
author?: string
assignee?: string
commenter?: string
mentions?: string
/**
 * @minItems 1
 * @maxItems 100
 */
labels?: string[]
commentsCount?: NumericRangeContinuationInput
reactionCount?: NumericRangeContinuationInput
linked?: boolean
/**
 * @minItems 1
 * @maxItems 3
 */
matchIn?: ("title" | "body" | "comments")[]
reviewedBy?: string
mergedAt?: DateRangeContinuationInput
isMerged?: boolean
headRef?: string
baseRef?: string
}
sort?: ({
by: ("relevance" | "commentsCount" | "reactionCount")
order?: "desc"
} | {
by?: ("createdAt" | "updatedAt")
order?: SortOrder
})
} | {
operation: "issue"
/**
 * @minItems 1
 * @maxItems 100
 */
keywords?: string[]
limit?: number
/**
 * @minItems 1
 * @maxItems 12
 */
fields?: ("number" | "owner" | "repo" | "title" | "state" | "author" | "createdAt" | "updatedAt" | "labels" | "commentsCount" | "reactionCount" | "body")[]
owner: string
repo: string
filters?: {
state?: ("open" | "closed")
createdAt?: DateRangeContinuationInput
updatedAt?: DateRangeContinuationInput
closedAt?: DateRangeContinuationInput
author?: string
assignee?: string
commenter?: string
mentions?: string
/**
 * @minItems 1
 * @maxItems 100
 */
labels?: string[]
commentsCount?: NumericRangeContinuationInput
reactionCount?: NumericRangeContinuationInput
linked?: boolean
/**
 * @minItems 1
 * @maxItems 3
 */
matchIn?: ("title" | "body" | "comments")[]
}
sort?: ({
by: ("relevance" | "commentsCount" | "reactionCount")
order?: "desc"
} | {
by?: ("createdAt" | "updatedAt")
order?: SortOrder
})
} | {
operation: "commit"
owner: string
repo: string
/**
 * @minItems 1
 * @maxItems 8
 */
fields?: ("commitSha" | "owner" | "repo" | "messageHeadline" | "committedAt" | "author" | "committer" | "messageBody")[]
limit?: number
/**
 * @minItems 1
 * @maxItems 100
 */
keywords: string[]
filters?: {
author?: string
committer?: string
committedAt?: DateRangeContinuationInput
}
} | {
operation: "commit"
owner: string
repo: string
/**
 * @minItems 1
 * @maxItems 8
 */
fields?: ("commitSha" | "owner" | "repo" | "messageHeadline" | "committedAt" | "author" | "committer" | "messageBody")[]
limit?: number
path?: string
ref?: string
filters?: {
author?: string
committer?: string
committedAt?: DateRangeContinuationInput
}
} | {
operation: "workflowRun"
owner: string
repo: string
workflow?: string
ref?: string
filters?: {
event?: string
status?: ("completed" | "action_required" | "cancelled" | "failure" | "neutral" | "skipped" | "stale" | "success" | "timed_out" | "in_progress" | "queued" | "requested" | "waiting" | "pending")
createdAt?: DateRangeContinuationInput
}
limit?: number
} | {
operation: "codeScanningAlert"
owner: string
repo: string
filters?: {
state?: ("open" | "closed" | "dismissed" | "fixed")
severity?: ("critical" | "high" | "medium" | "low")
}
limit?: number
} | {
operation: "dependabotAlert"
owner: string
repo: string
filters?: {
state?: ("open" | "dismissed" | "fixed" | "auto_dismissed")
severity?: ("critical" | "high" | "medium" | "low")
}
limit?: number
} | {
operation: "diff"
owner: string
repo: string
/**
 * @minItems 1
 * @maxItems 100
 */
matchString: string[]
regexEngine?: RegexEngine
path?: string
ref?: string
limit?: number
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface GhGetHistoryItemRelatedCall {
kind?: "related"
tool: "ghGetHistoryItem"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
owner: string
repo: string
operation: "pullRequest"
number: number
/**
 * @minItems 1
 * @maxItems 10
 */
sections?: ("stats" | "body" | "comments" | "reviewComments" | "reviews" | "commits" | "files" | "hunks" | "patches" | "commitFiles")[]
reviewPath?: string
bots?: boolean
pathRegex?: string
/**
 * @minItems 1
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 7
 */
fileStatus?: ("added" | "removed" | "modified" | "renamed" | "copied" | "changed" | "unchanged")[]
} | {
owner: string
repo: string
operation: "pullRequest"
number: number
/**
 * @minItems 1
 * @maxItems 10
 */
sections?: ("stats" | "body" | "comments" | "reviewComments" | "reviews" | "commits" | "files" | "hunks" | "patches" | "commitFiles")[]
reviewPath?: string
bots?: boolean
pathRegex?: string
/**
 * @minItems 1
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 7
 */
fileStatus?: ("added" | "removed" | "modified" | "renamed" | "copied" | "changed" | "unchanged")[]
matchString: TextMatchTerms
contextLines?: {
before?: number
after?: number
}
regexEngine?: RegexEngine
caseMode?: CaseMode
} | {
owner: string
repo: string
operation: "issue"
number: number
/**
 * @minItems 1
 * @maxItems 2
 */
sections?: ("body" | "comments")[]
bots?: boolean
} | {
owner: string
repo: string
operation: "issue"
number: number
/**
 * @minItems 1
 * @maxItems 2
 */
sections?: ("body" | "comments")[]
bots?: boolean
matchString: TextMatchTerms
contextLines?: {
before?: number
after?: number
}
regexEngine?: RegexEngine
caseMode?: CaseMode
} | {
owner: string
repo: string
operation: "commit"
ref: string
/**
 * @minItems 1
 * @maxItems 4
 */
sections?: ("stats" | "files" | "hunks" | "patches")[]
pathRegex?: string
/**
 * @minItems 1
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 7
 */
fileStatus?: ("added" | "removed" | "modified" | "renamed" | "copied" | "changed" | "unchanged")[]
} | {
owner: string
repo: string
operation: "commit"
ref: string
/**
 * @minItems 1
 * @maxItems 4
 */
sections?: ("stats" | "files" | "hunks" | "patches")[]
pathRegex?: string
/**
 * @minItems 1
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 7
 */
fileStatus?: ("added" | "removed" | "modified" | "renamed" | "copied" | "changed" | "unchanged")[]
matchString: TextMatchTerms
contextLines?: {
before?: number
after?: number
}
regexEngine?: RegexEngine
caseMode?: CaseMode
} | {
owner: string
repo: string
operation: "compare"
baseRef: string
headRef: string
/**
 * @minItems 1
 * @maxItems 5
 */
sections?: ("commits" | "stats" | "files" | "hunks" | "patches")[]
pathRegex?: string
/**
 * @minItems 1
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 7
 */
fileStatus?: ("added" | "removed" | "modified" | "renamed" | "copied" | "changed" | "unchanged")[]
} | {
owner: string
repo: string
operation: "compare"
baseRef: string
headRef: string
/**
 * @minItems 1
 * @maxItems 5
 */
sections?: ("commits" | "stats" | "files" | "hunks" | "patches")[]
pathRegex?: string
/**
 * @minItems 1
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 7
 */
fileStatus?: ("added" | "removed" | "modified" | "renamed" | "copied" | "changed" | "unchanged")[]
matchString: TextMatchTerms
contextLines?: {
before?: number
after?: number
}
regexEngine?: RegexEngine
caseMode?: CaseMode
} | {
owner: string
repo: string
operation: "workflowRun"
runId: number
jobId?: number
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface ArtifactSearchRelatedCall {
kind?: "related"
tool: "artifactSearch"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
operation: "resolve"
preview?: boolean
ecosystem: "npm"
packageName: string
version?: string
registryUrl?: string
view?: ArtifactSearchViewContinuationInput
} | {
operation: "search"
preview?: boolean
/**
 * @minItems 1
 * @maxItems 100
 */
keywords: string[]
limit?: number
view?: ArtifactSearchViewContinuationInput
ecosystem: "npm"
registryUrl?: string
} | {
operation: "resolve"
preview?: boolean
ecosystem: ("pypi" | "crates")
packageName: string
version?: string
view?: ArtifactSearchViewContinuationInput
} | {
operation: "resolve"
preview?: boolean
ecosystem: "maven"
packageName: string
version?: string
view?: ArtifactSearchViewContinuationInput
} | {
operation: "resolve"
preview?: boolean
ecosystem: ("nuget" | "go" | "packagist" | "rubygems")
packageName: string
version?: string
view?: ArtifactSearchViewContinuationInput
} | {
operation: "search"
preview?: boolean
/**
 * @minItems 1
 * @maxItems 100
 */
keywords: string[]
limit?: number
view?: ArtifactSearchViewContinuationInput
ecosystem: ("crates" | "maven" | "nuget" | "go" | "packagist" | "rubygems")
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface GhCloneRepoRelatedCall {
kind?: "related"
tool: "ghCloneRepo"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: {
owner: string
repo: string
ref?: string
/**
 * @minItems 1
 * @maxItems 100
 */
paths?: string[]
}[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface LocalSearchRelatedCall {
kind?: "related"
tool: "localSearch"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: {
rgCommand: string
minify?: boolean
}[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface StructureSearchRelatedCall {
kind?: "related"
tool: "structureSearch"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
path?: string
view?: StructureSearchView
includeHidden?: boolean
includeIgnored?: boolean
entryType?: ("file" | "directory")
/**
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 100
 */
extensions?: string[]
/**
 * @maxItems 100
 */
exclude?: string[]
defaultExcludes?: boolean
limit?: number
operation: "tree"
maxDepth?: number
} | {
path?: string
view?: StructureSearchView
includeHidden?: boolean
includeIgnored?: boolean
entryType?: ("file" | "directory")
/**
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 100
 */
extensions?: string[]
/**
 * @maxItems 100
 */
exclude?: string[]
defaultExcludes?: boolean
limit?: number
operation: "files"
maxDepth?: number
testCode?: ("include" | "exclude" | "only")
minDepth?: number
pathRegex?: string
nameRegex?: string
empty?: boolean
modifiedAt?: LocalTimeRangeContinuationInput
accessedAt?: LocalTimeRangeContinuationInput
bytes?: NumericRangeContinuationInput
permissions?: string
access?: ("executable" | "readable" | "writable")
sort?: ({
by: "traversal"
order?: "asc"
} | {
by: ("modifiedAt" | "bytes" | "totalLines")
order?: SortOrder
} | {
by?: ("name" | "path")
order?: SortOrder
})
} | {
content?: string
path?: string
/**
 * @maxItems 100
 */
exclude?: string[]
defaultExcludes?: DefaultExcludesContinuationInput
includeIgnored?: boolean
includeHidden?: boolean
testCode?: TestCodeContinuationInput
/**
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 100
 */
extensions?: string[]
parser?: AstParser
parserGlobs?: AstParserGlobsContinuationInput
limit?: number
operation: "match"
scope?: AstMatchScopeContinuationInput
maxDepth?: number
sort?: ({
by?: "path"
order?: SortOrder
} | {
by: "matchCount"
order?: SortOrder
})
rule: (AstRule & {
field?: {
[k: string]: unknown
}
stopBy?: {
[k: string]: unknown
}
[k: string]: unknown
})
view?: "content"
includeCaptures?: boolean
includeProvenance?: boolean
} | {
content?: string
path?: string
/**
 * @maxItems 100
 */
exclude?: string[]
defaultExcludes?: DefaultExcludesContinuationInput
includeIgnored?: boolean
includeHidden?: boolean
testCode?: TestCodeContinuationInput
/**
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 100
 */
extensions?: string[]
parser?: AstParser
parserGlobs?: AstParserGlobsContinuationInput
limit?: number
operation: "match"
scope?: AstMatchScopeContinuationInput
maxDepth?: number
sort?: ({
by?: "path"
order?: SortOrder
} | {
by: "matchCount"
order?: SortOrder
})
rule: (AstRule & {
field?: {
[k: string]: unknown
}
stopBy?: {
[k: string]: unknown
}
[k: string]: unknown
})
view: ("paths" | "countMatches")
} | {
operation: "syntaxTree"
includeProvenance?: boolean
line?: number
namedOnly?: boolean
path: string
parser?: AstParser
} | {
operation: "syntaxTree"
includeProvenance?: boolean
line?: number
namedOnly?: boolean
content: string
parser: AstParser
} | {
path?: string
/**
 * @maxItems 100
 */
exclude?: string[]
defaultExcludes?: DefaultExcludesContinuationInput
includeIgnored?: boolean
includeHidden?: boolean
testCode?: TestCodeContinuationInput
/**
 * @maxItems 100
 */
include?: string[]
/**
 * @minItems 1
 * @maxItems 100
 */
extensions?: string[]
parser?: AstParser
parserGlobs?: AstParserGlobsContinuationInput
limit?: number
operation: "symbols"
symbolFilter?: AstSymbolFilterContinuationInput
/**
 * @minItems 1
 * @maxItems 100
 */
symbolKinds?: string[]
maxDepth?: number
includeProvenance?: boolean
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface LocalTimeRangeContinuationInput {
from?: string
to?: string
}
export interface AstMatchScopeContinuationInput {
start: AstScopePointContinuationInput
end: AstScopePointContinuationInput
mode?: ("contained" | "overlap")
}
export interface AstScopePointContinuationInput {
line: number
column?: number
}
export interface AstRule {
pattern?: (ARSyntax | {
context: ARSyntax
selector: ARSyntax
})
kind?: ARSyntax
regex?: ARSyntax
nthChild?: (number | string | StructuralOrdinal)
range?: StructuralRange
inside?: AstRule
has?: AstRule
precedes?: AstRule2
follows?: AstRule3
/**
 * @minItems 1
 * @maxItems 50
 */
all?: AstRule4[]
/**
 * @minItems 1
 * @maxItems 50
 */
any?: AstRule5[]
not?: AstRule6
field?: ARSyntax
stopBy?: (("neighbor" | "end") | AstRule7)
}
export interface StructuralOrdinal {
position: (number | string)
reverse?: boolean
ofRule?: AstRule1
}
export interface AstRule1 {
pattern?: (ARSyntax | {
context: ARSyntax
selector: ARSyntax
})
kind?: ARSyntax
regex?: ARSyntax
nthChild?: (number | string | StructuralOrdinal)
range?: StructuralRange
inside?: AstRule
has?: AstRule
precedes?: AstRule2
follows?: AstRule3
/**
 * @minItems 1
 * @maxItems 50
 */
all?: AstRule4[]
/**
 * @minItems 1
 * @maxItems 50
 */
any?: AstRule5[]
not?: AstRule6
field?: ARSyntax
stopBy?: (("neighbor" | "end") | AstRule7)
}
export interface StructuralRange {
start: StructuralPoint
end: StructuralPoint
}
export interface StructuralPoint {
line: number
column?: number
}
export interface AstRule2 {
pattern?: (ARSyntax | {
context: ARSyntax
selector: ARSyntax
})
kind?: ARSyntax
regex?: ARSyntax
nthChild?: (number | string | StructuralOrdinal)
range?: StructuralRange
inside?: AstRule
has?: AstRule
precedes?: AstRule2
follows?: AstRule3
/**
 * @minItems 1
 * @maxItems 50
 */
all?: AstRule4[]
/**
 * @minItems 1
 * @maxItems 50
 */
any?: AstRule5[]
not?: AstRule6
field?: ARSyntax
stopBy?: (("neighbor" | "end") | AstRule7)
}
export interface AstRule3 {
pattern?: (ARSyntax | {
context: ARSyntax
selector: ARSyntax
})
kind?: ARSyntax
regex?: ARSyntax
nthChild?: (number | string | StructuralOrdinal)
range?: StructuralRange
inside?: AstRule
has?: AstRule
precedes?: AstRule2
follows?: AstRule3
/**
 * @minItems 1
 * @maxItems 50
 */
all?: AstRule4[]
/**
 * @minItems 1
 * @maxItems 50
 */
any?: AstRule5[]
not?: AstRule6
field?: ARSyntax
stopBy?: (("neighbor" | "end") | AstRule7)
}
export interface AstRule4 {
pattern?: (ARSyntax | {
context: ARSyntax
selector: ARSyntax
})
kind?: ARSyntax
regex?: ARSyntax
nthChild?: (number | string | StructuralOrdinal)
range?: StructuralRange
inside?: AstRule
has?: AstRule
precedes?: AstRule2
follows?: AstRule3
/**
 * @minItems 1
 * @maxItems 50
 */
all?: AstRule4[]
/**
 * @minItems 1
 * @maxItems 50
 */
any?: AstRule5[]
not?: AstRule6
field?: ARSyntax
stopBy?: (("neighbor" | "end") | AstRule7)
}
export interface AstRule5 {
pattern?: (ARSyntax | {
context: ARSyntax
selector: ARSyntax
})
kind?: ARSyntax
regex?: ARSyntax
nthChild?: (number | string | StructuralOrdinal)
range?: StructuralRange
inside?: AstRule
has?: AstRule
precedes?: AstRule2
follows?: AstRule3
/**
 * @minItems 1
 * @maxItems 50
 */
all?: AstRule4[]
/**
 * @minItems 1
 * @maxItems 50
 */
any?: AstRule5[]
not?: AstRule6
field?: ARSyntax
stopBy?: (("neighbor" | "end") | AstRule7)
}
export interface AstRule6 {
pattern?: (ARSyntax | {
context: ARSyntax
selector: ARSyntax
})
kind?: ARSyntax
regex?: ARSyntax
nthChild?: (number | string | StructuralOrdinal)
range?: StructuralRange
inside?: AstRule
has?: AstRule
precedes?: AstRule2
follows?: AstRule3
/**
 * @minItems 1
 * @maxItems 50
 */
all?: AstRule4[]
/**
 * @minItems 1
 * @maxItems 50
 */
any?: AstRule5[]
not?: AstRule6
field?: ARSyntax
stopBy?: (("neighbor" | "end") | AstRule7)
}
export interface AstRule7 {
pattern?: (ARSyntax | {
context: ARSyntax
selector: ARSyntax
})
kind?: ARSyntax
regex?: ARSyntax
nthChild?: (number | string | StructuralOrdinal)
range?: StructuralRange
inside?: AstRule
has?: AstRule
precedes?: AstRule2
follows?: AstRule3
/**
 * @minItems 1
 * @maxItems 50
 */
all?: AstRule4[]
/**
 * @minItems 1
 * @maxItems 50
 */
any?: AstRule5[]
not?: AstRule6
field?: ARSyntax
stopBy?: (("neighbor" | "end") | AstRule7)
}
export interface AstSymbolFilterContinuationInput {
/**
 * @minItems 1
 * @maxItems 100
 */
terms: string[]
mode?: ("exact" | "substring" | "exactFirst")
caseMode?: CaseMode
}
export interface LocalFetchRelatedCall {
kind?: "related"
tool: "localFetch"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
path: string
limit?: number
view?: "content"
} | {
path: string
limit?: number
view?: "content"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
path: string
limit?: number
view?: "content"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
path: string
limit?: number
view: "compact"
} | {
path: string
limit?: number
view: "compact"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
path: string
limit?: number
view: "compact"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
path: string
limit?: number
view: "auto"
} | {
path: string
limit?: number
view: "auto"
/**
 * @minItems 1
 * @maxItems 100
 */
ranges: SourceLineRangeContinuationInput[]
block?: boolean
} | {
path: string
limit?: number
view: "auto"
matchString: TextMatchTerms
regexEngine?: RegexEngine
caseMode?: CaseMode
/**
 * @minItems 1
 * @maxItems 100
 */
ranges?: SourceLineRangeContinuationInput[]
block?: boolean
contextLines?: {
before?: number
after?: number
}
} | {
path: string
limit?: number
view: "symbols"
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface LspSearchRelatedCall {
kind?: "related"
tool: "lspSearch"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
workspaceRoot?: string
limit?: number
path: string
symbolName: string
line?: number
occurrence?: number
operation?: ("definition" | "typeDefinition" | "implementation")
view?: "content"
contextLines?: {
before?: number
after?: number
}
} | {
workspaceRoot?: string
limit?: number
path: string
symbolName: string
line?: number
occurrence?: number
operation?: ("definition" | "typeDefinition" | "implementation")
view: "files"
} | {
workspaceRoot?: string
limit?: number
path: string
symbolName: string
line?: number
occurrence?: number
operation: "references"
includeDeclaration?: boolean
view?: "content"
contextLines?: {
before?: number
after?: number
}
testCode?: TestCodeContinuationInput
} | {
workspaceRoot?: string
limit?: number
path: string
symbolName: string
line?: number
occurrence?: number
operation: "references"
includeDeclaration?: boolean
view: "files"
testCode?: TestCodeContinuationInput
} | {
workspaceRoot?: string
limit?: number
path: string
symbolName: string
line?: number
occurrence?: number
operation: "callers"
depth?: number
testCode?: TestCodeContinuationInput
} | {
workspaceRoot?: string
limit?: number
path: string
symbolName: string
line?: number
occurrence?: number
operation: ("callees" | "supertypes")
depth?: number
} | {
workspaceRoot?: string
limit?: number
path: string
symbolName: string
line?: number
occurrence?: number
operation: "subtypes"
depth?: number
} | {
workspaceRoot?: string
limit?: number
path: string
symbolName: string
line?: number
occurrence?: number
operation: "hover"
} | {
workspaceRoot?: string
limit?: number
path: string
operation: ("documentSymbols" | "diagnostic")
locals?: boolean
maxDepth?: number
} | {
workspaceRoot?: string
limit?: number
operation: "workspaceSymbol"
symbolName: string
path?: string
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface SecurityCheckRelatedCall {
kind?: "related"
tool: "securityCheck"
input: {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: ({
operation: "package"
preview?: boolean
ecosystem: ("npm" | "pypi" | "crates" | "maven" | "nuget" | "go" | "packagist" | "rubygems" | "Pub" | "Hex" | "SwiftURL" | "GitHub Actions" | "CRAN" | "Bioconductor" | "Debian" | "Ubuntu" | "Alpine" | "Rocky Linux" | "AlmaLinux" | "Red Hat" | "SUSE" | "openSUSE" | "Wolfi" | "Chainguard" | "Alpaquita" | "Mageia" | "openEuler" | "Azure Linux")
packageName: string
version?: string
release?: string
view?: SecurityCheckViewContinuationInput
} | {
operation: "url"
preview?: boolean
url: string
view?: SecurityCheckViewContinuationInput
} | {
operation: "advisory"
preview?: boolean
id: string
owner?: string
repo?: string
view?: SecurityCheckViewContinuationInput
} | {
operation: "commit"
preview?: boolean
ref: string
owner?: string
repo?: string
view?: SecurityCheckViewContinuationInput
} | {
operation: "repository"
preview?: boolean
owner: string
repo: string
view?: SecurityCheckViewContinuationInput
})[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
}
export interface GraphBuildNext {
[k: string]: GraphBuildContinueCall
}
export interface OutputPagination {
unit?: ("items" | "files" | "matches" | "lines" | "bytes" | "chars")
offset: number
length?: number
total?: number
oversized?: true
}
export interface Coverage {
state?: ("complete" | "partial" | "error")
reason?: string
[k: string]: unknown
}
export interface SkippedPaths {
entries: SkippedPath[]
sampled?: boolean
}
export interface SkippedPath {
path: string
cause: ("ignored" | "hidden" | "default-excluded" | "ignored-default-excluded" | "hidden-ignored" | "octocode-artifact" | "withheld" | "unreadable" | "unparsed")
count?: number
reason?: string
}
export interface GraphBuildDataError {
error: string
commitSha?: string
errorCode?: ErrorCode
errorClass?: ErrorClass
httpStatus?: number
retryable?: boolean
ssoUrl?: string
observedAt?: string
redacted?: boolean
rateLimit?: {
resource?: string
remaining?: number
resetEpochSeconds?: number
retryAfterSeconds?: number
}
hints?: RowHints
related?: RelatedCall[]
warnings?: string[]
next?: GraphBuildNext1
pagination?: OutputPagination
isPartial?: boolean
terminalLimit?: boolean
partialReasons?: PartialReason[]
coverage?: Coverage
graph?: string
root?: string
counts?: {
[k: string]: unknown
}
linkage?: {
linked: number
eligible: number
excluded: number
sites: number
ratio: (number | null)
population: "syntax-call-sites"
}
scan?: {
[k: string]: unknown
}
calls?: {
[k: string]: unknown
}
diagnostics?: {
[k: string]: unknown
}
skippedPaths?: SkippedPaths
pruned?: string[]
unfinishedJobBytes?: number
progress?: {
committedFiles: number
remainingFiles: number
}
scip?: ("indexed" | "failed")
reused?: true
[k: string]: unknown
}
export interface GraphBuildNext1 {
[k: string]: GraphBuildContinueCall
}
export interface GraphBuildDataProgress {
error?: string
commitSha?: string
errorCode?: ErrorCode
errorClass?: ErrorClass
httpStatus?: number
retryable?: boolean
ssoUrl?: string
observedAt?: string
redacted?: boolean
rateLimit?: {
resource?: string
remaining?: number
resetEpochSeconds?: number
retryAfterSeconds?: number
}
hints?: RowHints
related?: RelatedCall[]
warnings?: string[]
next?: GraphBuildNext2
pagination?: OutputPagination
isPartial?: boolean
terminalLimit?: boolean
partialReasons?: PartialReason[]
coverage?: Coverage
graph?: string
root?: string
counts?: {
[k: string]: unknown
}
linkage?: {
linked: number
eligible: number
excluded: number
sites: number
ratio: (number | null)
population: "syntax-call-sites"
}
scan?: {
[k: string]: unknown
}
calls?: {
[k: string]: unknown
}
diagnostics?: {
[k: string]: unknown
}
skippedPaths?: SkippedPaths
pruned?: string[]
unfinishedJobBytes?: number
progress: {
committedFiles: number
remainingFiles: number
}
scip?: ("indexed" | "failed")
reused?: true
[k: string]: unknown
}
export interface GraphBuildNext2 {
[k: string]: GraphBuildContinueCall
}
export interface GraphBuildOutputError {
error: string
errorCode: ErrorCode
errorClass?: ErrorClass
details?: string[]
hints?: RowHints
related?: RelatedCall[]
}
export interface GraphQueryInputQueries {
/**
 * @minItems 1
 * @maxItems 5
 */
queries: GraphQueryQuery[]
responseChars?: number
mainGoal?: string
reasoning?: string
}
export interface GraphQueryStats {
operation: "stats"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
view?: GraphQueryStatsView
}
export interface GraphQueryFind {
operation: "find"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
kind?: ("file" | "symbol" | "package")
target?: string
}
export interface GraphQueryCandidates {
operation: "candidates"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
target: GraphReferencetarget
kind?: GraphReferencekind
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
}
export interface GraphQueryNode {
operation: "node"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
target: GraphReferencetarget
kind?: GraphReferencekind
}
export interface GraphQuerySymbols {
operation: "symbols"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
target?: (string | string[])
kind?: ("file" | "symbol" | "package")
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
}
export interface GraphQueryTraversal {
operation: ("deps" | "dependents" | "callers" | "callees" | "walk")
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
target: GraphReferencetarget
kind?: GraphReferencekind
edges?: GraphEdgeedges
confidence?: GraphEdgeconfidence
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
direction?: ("out" | "in" | "both")
depth?: number
list?: string
}
export interface GraphQueryGroupedTraversal {
operation: ("deps" | "dependents" | "callers")
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
target: GraphReferencetarget
kind?: GraphReferencekind
edges?: GraphEdgeedges
confidence?: GraphEdgeconfidence
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
direction?: ("out" | "in" | "both")
depth?: number
list?: string
view: ("files" | "modules")
}
export interface GraphQueryPath {
operation: "path"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
target: GraphReferencetarget
kind?: GraphReferencekind
edges?: GraphEdgeedges
confidence?: GraphEdgeconfidence
to: string
direction?: ("out" | "in" | "both")
}
export interface GraphQueryCycles {
operation: "cycles"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
edges?: GraphEdgeedges
confidence?: GraphEdgeconfidence
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
cycle?: string
list?: string
}
export interface GraphQueryHubs {
operation: "hubs"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
edges?: GraphEdgeedges
confidence?: GraphEdgeconfidence
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
kind?: ("file" | "symbol" | "package")
direction?: ("in" | "out")
rankBy?: ("degree" | "pageRank")
}
export interface GraphQueryMap {
operation: "map"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
target?: (string | string[])
}
export interface GraphQueryCochange {
operation: "cochange"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
target: string
}
export interface GraphQueryDiagnostics {
operation: "diagnostics"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
target?: string
}
export interface GraphQueryWitnesses {
operation: "witnesses"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
edges?: GraphEdgeedges
confidence?: GraphEdgeconfidence
target?: (string | string[])
to?: string
symbolName?: string
}
export interface GraphQueryUnresolved {
operation: "unresolved"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
target?: (string | string[])
edges?: GraphEdgeedges
symbolName?: string
/**
 * @minItems 1
 * @maxItems 17
 */
reasons?: ("external-package" | "not-declared-in-repo" | "type-qualified-unmatched" | "member-unknown-receiver-in-repo" | "ambiguous" | "arity-mismatch" | "other" | "local-binding" | "recovered-declaration" | "constructor-target-unavailable" | "constructor-binding-not-assessed" | "unsupported-constructor-form" | "recovered-occurrence" | "scope-not-assessed" | "binding-unrepresented" | "unsupported-argument-form" | "unsupported-argument-group")[]
}
export interface GraphQueryStale {
operation: "stale"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
}
export interface GraphQueryIssues {
operation: "issues"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
list?: string
/**
 * @minItems 1
 * @maxItems 11
 */
detectors?: ("cycle" | "dir-cycle" | "unreachable-file" | "test-only" | "unused-export" | "export-only-local" | "undeclared-dependency" | "boundary-violation" | "unresolved-import" | "critical-file" | "single-point-of-failure")[]
/**
 * @minItems 1
 * @maxItems 100
 */
entries?: string[]
baseline?: string
minScore?: number
minTier?: (100 | 90 | 60)
}
export interface GraphQueryImpactTarget {
operation: "impact"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
kind?: ("file" | "symbol" | "package")
list?: string
target: string
/**
 * @minItems 1
 * @maxItems 100
 */
changed?: string[]
since?: string
depth?: number
confidence?: ("high" | "medium" | "low")
}
export interface GraphQueryImpactChanged {
operation: "impact"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
kind?: ("file" | "symbol" | "package")
list?: string
target?: {
[k: string]: unknown
}
/**
 * @minItems 1
 * @maxItems 100
 */
changed: string[]
since?: string
depth?: number
confidence?: ("high" | "medium" | "low")
}
export interface GraphQueryImpactSince {
operation: "impact"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
kind?: ("file" | "symbol" | "package")
list?: string
target?: {
[k: string]: unknown
}
changed?: {
[k: string]: unknown
}
since: string
depth?: number
confidence?: ("high" | "medium" | "low")
}
export interface GraphQueryDrift {
operation: "drift"
path?: GraphScopepath
graph?: GraphScopegraph
includeProvenance?: GraphScopeincludeProvenance
limit?: GraphPagelimit
offset?: GraphPageoffset
page?: GraphPagepage
list?: string
baseline: string
}
export interface GraphQueryInputCursor {
cursor: string
mainGoal?: string
reasoning?: string
}
export interface GraphQueryOutputResults {
warnings?: string[]
oversized?: true
next?: GraphQueryContinueCall
expiresAt?: string
replayed?: true
graph?: {
id: string
root?: string
createdAt?: string
partialReasons?: PartialReason[]
}
freshness?: {
fresh: boolean
analysisCurrent: boolean
}
results: {
index: number
meta?: {
evidence: {
kind: ("exact" | "lexical" | "structural" | "syntactic" | "semantic" | "provider")
confidence: ("low" | "medium" | "high")
[k: string]: unknown
}
diagnostics?: {
codes?: string[]
hints?: string[]
partial?: boolean
[k: string]: unknown
}
[k: string]: unknown
}
data: GraphQueryData
status?: RowStatus
rowPart?: {
part: number
of: number
continues?: {
array: string
index: number
}
text?: string
}
[k: string]: unknown
}[]
shared?: {
data: {
owner?: string
repo?: string
remote?: string
ref?: string
commitSha?: string
upstream?: string
worktree?: string
root?: string
workspaceRoot?: string
lsp?: {
[k: string]: unknown
}
partialReasons?: PartialReason[]
coverage?: {
[k: string]: unknown
}
}
}
hints?: RowHints
related?: RelatedCall[]
error?: {
[k: string]: unknown
}
errorCode?: {
[k: string]: unknown
}
errorClass?: {
[k: string]: unknown
}
details?: {
[k: string]: unknown
}
}
export interface GraphQueryContinueCall {
kind?: "continue"
tool: "graphQuery"
input: {
cursor: string
mainGoal?: string
reasoning?: string
}
}
export interface GraphQueryNext {
[k: string]: GraphQueryContinueCall
}
export interface OutputSourceEvidence {
snapshots: OutputSourceSnapshot[]
/**
 * @minItems 1
 */
representations: OutputTextRepresentation[]
/**
 * @minItems 1
 */
units: OutputAnalysisUnit[]
}
export interface OutputTextRepresentation {
id: string
sourceDigest: string
byteLength: number
producer: OutputSourceProducer
sourceIds: string[]
}
export interface OutputSourceProducer {
id: string
version: string
}
export interface OutputAnalysisUnit {
id: string
adapter: OutputSourceProducer
operation: AnalysisOperation
representationId: string
/**
 * @minItems 1
 */
regions: OutputSourceByteRange[]
}
export interface OutputSourceByteRange {
startByte: number
endByte: number
}
export interface OutputGraphImpactRow {
id: string
depth?: number
risk: ("changed" | "direct" | "likely" | "transitive" | "candidate")
confidence?: ("high" | "medium" | "low")
packageDistance?: number
from?: string
edgeLine?: number
edge?: string
via?: string
typesOnly?: true
roles?: string[]
config?: string
}
export interface OutputGraphResultRow {
sourceDigest?: string
sourceRange?: (OutputSourceByteRange | null)
sourceOrigin?: (OutputGraphSourceOrigin | null)
occurrenceId?: string
selectionByteRange?: OutputSourceByteRange
selectionOrigin?: OutputGraphSourceOrigin
parseAssessment?: OutputParseAssessment
testIdentity?: OutputTestIdentity
path?: string
symbolName?: string
kind?: string
language?: string
depth?: number
via?: string
column?: number
endLine?: number
endColumn?: number
category?: ("file" | "cycle" | "transition" | "relation")
change?: ("added" | "removed" | "changed" | "resolved" | "staticToDynamic" | "dynamicToStatic")
from?: string
direction?: ("in" | "out")
to?: string
edge?: string
siteCount?: number
pageRank?: number
commits?: number
share?: number
linked?: boolean
nodes?: string[]
witness?: GraphCycleHop[]
files?: string[]
candidates?: (OutputGraphNodeEvidence | string)[]
declarations?: GraphMapDeclaration[]
evidence?: (string | {
members?: string[]
witness?: GraphWitnessHop[]
suggestedCuts?: GraphImport[]
dirs?: string[]
exports?: string[]
sites?: GraphFindingSite[]
mentionedIn?: (GraphMention[] | {
[k: string]: GraphMention[]
})
textMentions?: {
[k: string]: GraphMention[]
}
[k: string]: unknown
})
params?: string
returns?: string
importKind?: string
load?: ("eager" | "deferred" | "type" | "compile" | "data" | "unknown")
[k: string]: unknown
}
export interface OutputSourceOrigin {
analysisUnitId: string
/**
 * @minItems 1
 */
segments: OutputOriginSegment[]
}
export interface OutputOriginSegment {
sourceRange: OutputSourceByteRange
analysis: ("included" | "excluded")
/**
 * @minItems 1
 */
branches: OutputOriginBranch[]
}
export interface OutputOriginalSourceRange {
sourceId: string
rawRange: OutputSourceByteRange
}
export interface GraphCycleHop {
from: string
line?: number
}
export interface OutputGraphNodeEvidence {
sourceDigest?: string
sourceRange?: OutputSourceByteRange
sourceOrigin?: OutputGraphSourceOrigin
occurrenceId?: string
selectionByteRange?: OutputSourceByteRange
selectionOrigin?: OutputGraphSourceOrigin
parseAssessment?: OutputParseAssessment
testIdentity?: OutputTestIdentity
id?: string
kind?: string
symbolName?: string
language?: string
roles?: string[]
path?: string
line?: number
endLine?: number
exported?: boolean
test?: boolean
ecosystem?: string
parent?: string
params?: string
returns?: string
in?: {
[k: string]: number
}
out?: {
[k: string]: number
}
next?: {
[k: string]: unknown
}[]
[k: string]: unknown
}
export interface GraphMapDeclaration {
symbolName: string
kind: string
line: number
params?: string
returns?: string
refs?: number
}
export interface GraphImport {
from: string
to: string
line?: number
}
export interface GraphLanguageStat {
language: string
files: number
linking?: string
}
export interface GraphConfigChange {
path: string
scope: string
seeded?: boolean
keys?: string[]
}
export interface GraphUnlinkedImport {
path: string
line: number
message: string
}
export interface GraphResolvedFinding {
id: string
detector?: string
subject?: string
title?: string
}
export interface GraphPathHop {
sourceDigest?: string
sourceRange?: OutputSourceByteRange
sourceOrigin?: OutputGraphSourceOrigin
occurrenceId?: string
selectionByteRange?: OutputSourceByteRange
selectionOrigin?: OutputGraphSourceOrigin
parseAssessment?: OutputParseAssessment
testIdentity?: OutputTestIdentity
id?: string
kind?: string
symbolName?: string
language?: string
roles?: string[]
path?: string
line?: number
endLine?: number
exported?: boolean
test?: boolean
ecosystem?: string
edge?: string
via?: string
edgeLine?: number
confidence?: ("high" | "medium" | "low")
}
export interface GraphQueryOutputError {
error: string
errorCode: ErrorCode
errorClass?: ErrorClass
details?: string[]
hints?: RowHints
related?: RelatedCall[]
}
