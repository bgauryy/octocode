// One process, the same catalog and calls as stdio. Only tool commands load the CLI generator.
import {
  cliView,
  defineCli,
  defineLocalCommand,
  runCli,
} from '@octocodeai/mcp-to-cli';
import { graphCommand, packageVersion } from './invocation.ts';
import {
  checkArgs,
  invokeTool,
  savedCommands,
  SAVED_INSTRUCTIONS,
} from './mcp-server.ts';

export async function runToolCli(args: readonly string[]): Promise<number> {
  let failed = false;
  const spec = defineCli({
    name: 'octocode-graph',
    invocation: graphCommand().split(' '),
    version: packageVersion(),
    instructions: SAVED_INSTRUCTIONS,
    commands: Array.from(savedCommands.values(), command =>
      defineLocalCommand({
        ...command.tool,
        validate: input => {
          checkArgs(command.tool, input);
        },
        async run(input, context) {
          const answer = await invokeTool(
            command,
            () => input,
            context?.signal ?? new AbortController().signal
          );
          failed = Boolean(answer.isError);
          return cliView(answer.content[0].text, answer.structuredContent);
        },
      })
    ),
  });
  const status = await runCli(spec, args);
  return failed ? 1 : status;
}
