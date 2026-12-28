// Declaration anchors in the revisions pinned in local/README.md.
// Each row runs in a separate MCP process. Pooled runs share servers per workspace.
export const repositories = [
  ['rust', 'tokio/src/time/sleep.rs', 123, 'sleep'],
  ['rust', 'tokio/src/sync/mpsc/bounded.rs', 159, 'channel'],
  ['rust', 'tokio/src/task/spawn.rs', 174, 'spawn'],
  ['huge-go', 'pkg/kubelet/kubelet.go', 277, 'getContainerEtcHostsPath'],
  [
    'huge-go',
    'pkg/controller/deployment/deployment_controller.go',
    104,
    'NewDeploymentController',
  ],
  ['huge-ts', 'src/vs/base/common/strings.ts', 11, 'isFalsyOrWhitespace'],
  ['huge-ts', 'src/vs/base/common/arrays.ts', 73, 'binarySearch'],
  ['go', 'model/labels/labels_common.go', 53, 'StringNoSpace'],
  ['terraform', 'internal/addrs/module.go', 34, 'IsRoot'],
  ['langchain', 'libs/core/langchain_core/documents/base.py', 288, 'Document'],
  ['python', 'django/utils/text.py', 26, 'capfirst'],
  ['nextjs', 'packages/next/src/shared/lib/utils.ts', 338, 'getLocationOrigin'],
  [
    'typescript',
    'packages/typescript/src/api/diagnosticFormatter.ts',
    23,
    'diagnosticCategoryName',
  ],
  ['tsx', 'packages/common/src/utils.ts', 48, 'capitalizeString'],
  ['c', 'src/sds.c', 195, 'sdsnewlen'],
  ['cpp', 'include/nlohmann/detail/string_escape.hpp', 33, 'escape'],
];

export const expanded = [
  ...repositories,
  ['javascript', 'lodash.js', 1691, 'lodash'],
  ['python', 'django/utils/functional.py', 77, 'lazy'],
  ['c', 'src/sds.c', 205, 'sdsempty'],
  ['cpp', 'include/nlohmann/detail/string_escape.hpp', 75, 'unescape'],
];

const stress = [
  ...expanded,
  ['rust', 'tokio/src/task/yield_now.rs', 38, 'yield_now'],
  ['huge-ts', 'src/vs/base/common/arrays.ts', 122, 'quickSelect'],
  ['go', 'model/labels/labels_common.go', 84, 'MarshalJSON'],
  ['python', 'django/utils/text.py', 41, 'wrap'],
];

const burst = [
  ...stress,
  ['rust', 'tokio/src/time/sleep.rs', 62, 'sleep_until'],
  ['huge-go', 'pkg/kubelet/kubelet.go', 354, 'newCrashLoopBackOff'],
  ['huge-ts', 'src/vs/base/common/strings.ts', 58, 'htmlAttributeEncodeValue'],
  ['javascript', 'lodash.js', 1732, 'baseLodash'],
  ['go', 'model/labels/labels_common.go', 101, 'MarshalYAML'],
  ['terraform', 'internal/addrs/module.go', 60, 'Equal'],
  ['python', 'django/utils/text.py', 265, 'get_valid_filename'],
  ['nextjs', 'packages/next/src/shared/lib/utils.ts', 343, 'getURL'],
];

const surge = [
  ...burst,
  ['rust', 'tokio/src/time/sleep.rs', 312, 'is_elapsed'],
  ['huge-go', 'pkg/kubelet/kubelet.go', 374, 'staticPodURLHeaderAndKeys'],
  ['huge-ts', 'src/vs/base/common/arrays.ts', 20, 'tail'],
  ['go', 'model/labels/labels_common.go', 89, 'UnmarshalJSON'],
  ['python', 'django/utils/text.py', 73, 'add_truncation_text'],
  ['nextjs', 'packages/next/src/shared/lib/utils.ts', 355, 'isResSent'],
  ['c', 'src/sds.c', 210, 'sdsnew'],
  ['javascript', 'lodash.js', 1832, 'LazyWrapper'],
];

const profile = [
  ...surge,
  ['rust', 'tokio/src/time/sleep.rs', 305, 'deadline'],
  ['go', 'model/labels/labels_common.go', 57, 'stringImpl'],
  ['terraform', 'internal/addrs/module.go', 74, 'UniqueKey'],
  ['langchain', 'libs/core/langchain_core/documents/base.py', 59, 'Blob'],
  ['python', 'django/utils/text.py', 89, 'calculate_truncate_chars_length'],
  [
    'nextjs',
    'packages/next/src/shared/lib/utils.ts',
    359,
    'normalizeRepeatedSlashes',
  ],
  ['c', 'src/sds.c', 216, 'sdsdup'],
  ['javascript', 'lodash.js', 1850, 'lazyClone'],
];

const fleet = [
  ...profile,
  ['huge-ts', 'src/vs/base/common/strings.ts', 89, 'escapeRegExpCharacters'],
  ['go', 'model/labels/labels_common.go', 106, 'UnmarshalYAML'],
  ['go', 'model/labels/labels_common.go', 145, 'FromMap'],
  ['terraform', 'internal/addrs/module.go', 88, 'TargetContains'],
  ['terraform', 'internal/addrs/module.go', 171, 'Ancestors'],
  ['langchain', 'libs/core/langchain_core/documents/base.py', 34, 'BaseMedia'],
  ['python', 'django/utils/text.py', 185, 'Truncator'],
  ['python', 'django/utils/text.py', 282, 'get_text_list'],
  ['python', 'django/utils/text.py', 308, 'normalize_newlines'],
  ['nextjs', 'packages/next/src/shared/lib/utils.ts', 470, 'stringifyError'],
  ['c', 'src/sds.c', 199, 'sdstrynewlen'],
  ['c', 'src/sds.c', 341, 'sdsMakeRoomFor'],
  ['c', 'src/sds.c', 369, 'sdsResize'],
  ['javascript', 'lodash.js', 1743, 'LodashWrapper'],
  ['javascript', 'lodash.js', 1869, 'lazyReverse'],
  ['javascript', 'lodash.js', 1889, 'lazyValue'],
];

export const workloads = new Map([
  ['--repos', repositories],
  ['--scale', expanded],
  ['--stress', stress],
  ['--burst', burst],
  ['--surge', surge],
  ['--profile', profile],
  ['--fleet', fleet],
]);

// Names in the pinned source and in hover markup must be whole identifiers.
export function containsSymbol(text, name) {
  return (
    typeof text === 'string' &&
    new RegExp(`\\b${RegExp.escape(name)}\\b`).test(text)
  );
}
