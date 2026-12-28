// JavaScript dialogs (alert, confirm, prompt, beforeunload) on a Firefox tab. The host session leaves prompts open
// (unhandledPromptBehavior ignore); the running plan answers each one from its dialog setting, dismissing by default.
import type { BidiClient } from './bidi.mjs';
import type { EventLog } from './events.mjs';

export type DialogSpec =
  'accept' | 'dismiss' | { accept: boolean; promptText?: string };
export type DialogAnswer = { accept: boolean; promptText?: string };
export type HandledDialog = {
  type: string;
  message: string;
  accepted: boolean;
  promptText?: string;
};

export const DISMISS: DialogAnswer = { accept: false };

/** The answer a dialog spec stands for; throws on a shape the contract does not allow. */
export function normalizeDialog(spec: unknown): DialogAnswer {
  if (spec === 'accept') return { accept: true };
  if (spec === 'dismiss') return DISMISS;
  if (typeof spec === 'object' && spec !== null) {
    const { accept, promptText } = spec as Record<string, unknown>;
    if (typeof accept === 'boolean')
      return {
        accept,
        ...(typeof promptText === 'string' ? { promptText } : {}),
      };
  }
  throw new Error(
    'dialog must be "accept", "dismiss" or {accept: boolean, promptText?: string}'
  );
}

/** Answers dialogs of one tab as they open; `answer` is what the current step wants. */
export class DialogHandler {
  answer: DialogAnswer = DISMISS;
  private handled: HandledDialog[] = [];

  constructor(
    private readonly client: BidiClient,
    private readonly context: string,
    private readonly log: (line: string) => void
  ) {}

  attach(events: EventLog) {
    events.onPrompt = params => {
      void this.respond(params);
    };
  }

  /** Dismisses a dialog a previous call left open (no such alert is fine). */
  async sweep() {
    await this.client
      .send('browsingContext.handleUserPrompt', {
        context: this.context,
        accept: false,
      })
      .catch(() => undefined);
  }

  private async respond(params: Record<string, unknown>) {
    const answer = this.answer;
    const type = typeof params.type === 'string' ? params.type : 'alert';
    const message = typeof params.message === 'string' ? params.message : '';
    const row: HandledDialog = {
      type,
      message,
      accepted: answer.accept,
      ...(answer.accept && type === 'prompt' && answer.promptText !== undefined
        ? { promptText: answer.promptText }
        : {}),
    };
    try {
      await this.client.send('browsingContext.handleUserPrompt', {
        context: this.context,
        accept: answer.accept,
        ...(row.promptText === undefined ? {} : { userText: row.promptText }),
      });
      this.handled.push(row);
      this.log(
        `[DIALOG] ${type} ${answer.accept ? 'accepted' : 'dismissed'} ${JSON.stringify(message.slice(0, 200))}`
      );
    } catch (error) {
      this.log(
        `[FINDING] DIALOG_UNHANDLED ${type} ${error instanceof Error ? error.message : String(error)}`
      );
    }
  }

  /** The dialogs answered since the last call. */
  take(): HandledDialog[] {
    const rows = this.handled;
    this.handled = [];
    return rows;
  }
}
