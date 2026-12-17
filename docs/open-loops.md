# Open loops

An open loop is a piece of work that waits on someone by mail: "get Dana's signed contract back by
Friday". It follows one conversation until its goal is met. MailCraft's AI can work a loop for
you, writing the messages and chasing when nobody answers, and you can also track a conversation
yourself, with no AI. **Open loops** lists them all, with the sent mail you're waiting on and the
promises found in your mail.

## Where they are

**Open loops** is in the folder pane, once there's a loop or a model is set up in AI settings.
It counts the loops that need you. It opens in place of the message list and lists
every account's loops:

- **Needs you**: a message waits for your approval, or the loop asks you something (why is said
  on its card).
- **Working**: MailCraft's AI is writing, a message is held in the Outbox, or a reply came.
- **Waiting**: its message went, and it waits for a reply or a date.
- **Waiting on others**: sent mail nobody answered (No answer yet) and sent mail you flagged to
  follow up, that no loop follows. **Track as an open loop** makes one a loop.
- **Your commitments** and **Owed to you**: promises and requests found in your mail (below).
- **Recently done**: loops done or failed in the last week.

Each loop's card says where it stands, what comes next, whom it writes to, the last delivery
report or read receipt, and what's left of your approval. **Details** shows what each recipient's
copy did (delivered, read, answered) and the loop's history. From the card you can open the chat
MailCraft's AI worked in, cancel a held message, pause or resume the loop, mark it done, or reopen
it.

## Starting one

- **Yourself**: **Track as an open loop** on mail you're waiting on. The loop waits for a reply,
  and asks you if none comes by its deadline. Nothing is sent.
- **From a chat with MailCraft's AI**: ask it to get something done by mail. It proposes the loop
  on a **Start an open loop** card: the goal, the first message and whom it goes to, and how many
  follow-ups may go after it without asking, for how many days. Change the count and the days
  there, then **Approve** or **Decline**. Nothing starts until you approve.

## What MailCraft's AI may send without asking

Approving a loop's first message approves that conversation: its recipients, a number of
follow-ups (at most 10; 3 unless you or the AI's proposal say otherwise) and a number of days (at
most 90; 30 unless said otherwise). Within that, its chasers and replies go without asking. Everything else is asked: the
first message of any conversation, anyone new, another conversation, and anything past the count
or the days. A message with Bcc or attachments is always asked, and so is one the checks before
sending flag. At most 20 messages an hour and 100 a day go from an account, and at most 3 a day
to one person, across all loops.

A reply that woke MailCraft's AI sends without asking only if it read nothing outside that
conversation; otherwise its message waits for you. Everything it sends waits in the Outbox for 5
minutes first, so **Cancel send** can stop it. **Ask before every message the AI sends**, the
switch at the top of Open loops, makes every message wait for your approval.

## What moves a loop

- A reply from someone it waits on wakes MailCraft's AI to read it.
- Someone else writing in the conversation asks you, and doesn't wake it.
- A date or a deadline passing: a chaser is written (in your work hours), or a loop you track
  yourself asks you.
- A delivery report saying a message didn't arrive asks you. Delivery reports are asked for on
  every message the AI sends, where the account's outgoing (SMTP) server offers them; matched reports are filed
  to the account's Archive (**Show in Inbox** brings one back). Read receipts are asked for only
  if you tick **Ask for read receipts** when you approve a loop's message, and the recipient's
  mail program may not send one.

Each time it wakes, MailCraft's AI works in a chat of its own. Those chats aren't in the
assistant's chat list: open one from its loop.

## When a loop needs you

A notification says so: **Open** (or a click on it) shows the loop in Open loops. A message is
never approved from a notification. For an account kept online only, the notification doesn't
say the loop's goal.

## Commitments

For an account you turn it on for, MailCraft's AI reads new mail in its Inbox and Sent for who
promised what to whom, and by when. It uses the model for quick decisions, and only where that
account's mail may go to it. It's off for every account until you turn it on; there's no switch
in the window yet, so turn it on with
`mailcraft-cli run options.commitments '{"account": "<id>", "on": true}'`.

Each commitment shows whom it's with and when it's due; a click shows the message it was found
in. **Keep** confirms it, **Mark done** closes it, and **Not a commitment** dismisses it. For
what someone owes you, **Chase with an open loop** makes a loop that waits for their answer until
the day it's due.

## Privacy

Loops and commitments are kept on this computer, encrypted as chats are where there's a keychain.
A loop's work goes only to a model its account's mail may go to: an account kept to local models
is only ever worked by a local one, and with none set up its loops ask you.

AI agents connected over MCP read the loops, the mail waited on and the commitments with
`open_loops`, only for the accounts they may read ([MCP](mcp.md)). A command they ask to run is
asked about in the window first; approving a loop's message (`loop.approve`), starting a proposed
loop (`loop.approveStart`), declining, reopening or resuming one, and changing how the AI sends
are refused to them, and so is approving either through `assistant.decide`.

## Commands

`loops.open`, `loop.list`, `loop.get`, `loop.track`, `loop.approve`, `loop.approveStart`,
`loop.decline`, `loop.cancelSend`, `loop.pause`, `loop.resume`, `loop.done`, `loop.reopen`,
`loop.delete`, `loop.revokeApproval`, `loop.reportToInbox`, `options.agentSendHold` (1 to 60
minutes), `options.agentSendingPaused`, and the `commitment.*` commands. `mailcraft-cli commands`
lists each with its parameters.
