# Pro slot

The official Noah build mounts its Svelte components here at build time.
This folder is intentionally empty in the public repository: the Community
build compiles without any private modules.

A module is a folder with an `index.ts` that imports `registerExtension` from
`$lib/extensions.svelte` and registers a component:

```ts
import register from "./PlanActions.svelte";
import { registerExtension } from "$lib/extensions.svelte";

registerExtension({ slot: "plan", component: register });
```

Supported slots: `plan` (Plan dialog), `settings` (settings sections) and
`tab` (service tabs). Components are rendered only when the edition reported by
`get_edition()` includes the feature they rely on.
