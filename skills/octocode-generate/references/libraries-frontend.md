Load when a web or mobile frontend feature needs state, data fetching, forms, styling, components or routing. [Libraries](libraries.md) holds the rule for adding a library and the version check to run on the chosen set.

# Frontend libraries

## State, data fetching and forms

| Need | Library |
|---|---|
| Server data: fetching, caching, invalidation | The framework's loaders/server data facilities first; TanStack Query 5 or SWR when client caching/refetching needs exceed them. Never mirror remote data into a global store |
| Small global UI state (React, React Native) | Zustand 5; Jotai for many independent atoms; Redux Toolkit 2 for large teams or existing Redux |
| Vue store | Pinia |
| Explicit state machines | XState 5 |
| Shared state across islands or frameworks | nanostores |
| Forms | React Hook Form; TanStack Form for framework-agnostic typed forms |

Start with component and URL state; add a store only when distant components share state.

For asynchronous flows, cache ownership, mutation invalidation and race/retry checks, use [state and caching](state-and-caching.md). Justify each added library against the platform alternative; verify the selected version's runtime/SSR compatibility, peer requirements, accessible behavior and client bundle cost.

## UI and mobile

Follow the chosen design system and framework first. Candidates: Tailwind CSS 4 for styling; shadcn (copies source you own) on Radix primitives for components; TanStack Router or React Router for SPA routing. React Native: Expo Router for navigation, NativeWind for Tailwind classes, FlashList for long lists when their size warrants virtualization. Select only what the in-scope UI needs.
