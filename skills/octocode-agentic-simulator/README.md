# Octocode Agentic Simulator skill

Use this skill to build or assess simulator flows, interpret virtual-time results, and decide whether a real harness behavior is represented well enough to test. It emphasizes explicit assumptions, fixed acceptance obligations, boundary scenarios, and clear limits on what synthetic evidence means.

The simulator is an offline discrete-event model. A passing graph can establish that the declared tasks, costs, limits, and symbolic evidence behaved as modeled. Message nodes can declare required acknowledgements or replies, but the model does not cover live recipient resolution, transport retries, duplicate delivery, atomic ack storage, or byte limits. It cannot inspect arbitrary source or judge whether an LLM answer is true. Always pair an important simulator result with the real harness check that decides the production claim.

From the Octocode repository, the package is `packages/octocode-agentic-simulator`. Start with its README and schema for current fields and bounds. The skill's run commands assume the package directory is the working directory.
