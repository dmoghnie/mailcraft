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
report or read receipt, and what's left of your approval. A message that went with no report
since says **Delivery unknown**: sent isn't delivered. **Details** shows what each recipient's
copy did (delivered, read, answered) and the loop's history. From the card you can open the chat
MailCraft's AI worked in, pause or resume the loop, mark it done, or reopen it; **Cancel send**
is beside a held message, on the line that says when it goes. It takes that one message back;
the loop then asks you what to do. **Pause** is for what comes later: it stops MailCraft's AI
working on the loop, and a message already held still goes unless you cancel it. MailCraft says
which happened: the message was taken out of the Outbox and never went, or it was already on its
way and wasn't cancelled. A message that has gone is never offered to be taken back.

## On the conversation

Where a conversation's mail is read, the loop that follows it is said over it: its goal, where it
stands, who it waits on (you, MailCraft's AI, its held message, or the other side), its next
check or deadline, and whether the work goes on with MailCraft closed. It does where **Work in
the background** is on (**File › Options › General**, a Mac); elsewhere MailCraft has to stay
open. **Show the open loop**, **Open the chat**, **Pause**, **Mark done** and **Cancel send** are
there, and a commitment found in the conversation has its buttons there too.

The plan the loop's chat wrote is listed under it. A plan is the model's own writing, so each step
says **Proposed**; one the model marked done counts as done only while as many of that reply's
tool calls were seen to happen (one that ran, a change approved and made). The plan over a reply
in the chat counts its steps the same way.

## Starting one

- **Yourself**: **Track as an open loop** on mail you're waiting on. The loop waits for a reply,
  and asks you if none comes by its deadline. Nothing is sent.
- **From a chat with MailCraft's AI**: ask it to get something done by mail. It proposes the loop
  on a **Start an open loop** card: the goal, the first message with whom it's from and to, who
  the AI added to the conversation it answers, when the message would leave the Outbox, and how
  many follow-ups may go after it without asking, for how many days and until when. Change the
  count and the days there. The button says what it does: **Queue first message** holds the
  message in the Outbox, then sends it; **Track this thread** sends nothing and waits for a
  reply. Where the first message answers a conversation, **Track without sending** starts the
  loop without it: the draft is dropped, nothing is sent, and the loop waits for a reply there.
  Nothing starts until you press one, or **Decline**.

One line on each card tells what happens now from what's allowed later: **Queue 1 now · Allow up
to 2 more through Fri Jan 8 10:00 (UTC+04:00)**. The time the allowance ends is said with its time
zone. While **Ask before every message the AI sends** is on, the line says each later message is
asked, whatever the card allows. The signature your account adds under the message is shown
under it, and so are any blind copies: all of what goes is on the card.

A later message that waits for you has a card of its own: its subject and text are boxes you can
change, beside whom it goes to; anyone new to the conversation and any file added are said so
they stand out. A message you changed is checked again before it's queued. If the checks find
something new in it, it isn't sent: the card shows what was found, and you approve that version.
An approval for a message that changed since you read it is refused.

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
minutes first, so **Cancel send** can stop it; **AI settings › Automations › Open loops** sets
that hold, 1 to 60 minutes. **Ask before every message the AI sends**, the switch at the top of
Open loops and in those settings, makes every message wait for your approval.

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

## When it isn't known whether a message went

A loop's message that left the Outbox with no word of it, and no copy in Sent Items an hour
later (MailCraft closed as it went, say), may or may not have gone. The loop asks you, and until
that's settled nothing more is sent for it: it can't be reopened, and the chat it works in
isn't asked again, so the message can't go twice. Its card, its conversation's mail and its chat
all offer the same three things. **Check sending status** looks in Sent Items again: a copy
there settles it as sent. With no copy, your word does: **It went** (the loop waits for a
reply) or **It didn't go** (the send is forgotten, and the loop goes back to work).

## When a loop needs you

A notification says so: **Open** (or a click on it) shows the loop in Open loops. A message is
never approved from a notification. For an account kept online only, the notification doesn't
say the loop's goal.

## Commitments

For an account you turn it on for, MailCraft's AI reads new mail in its Inbox and Sent for who
promised what to whom, and by when. It uses the model for quick decisions, and only where that
account's mail may go to it. It's off for every account until you turn it on, in **AI settings ›
Automations › Open loops** (`options.commitments`).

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

`loops.open`, `loop.list`, `loop.get`, `loop.show`, `loop.track`, `loop.approve`,
`loop.approveStart`, `loop.decline`, `loop.cancelSend`, `loop.pause`, `loop.resume`, `loop.done`,
`loop.reopen`, `loop.checkSend`, `loop.delete`, `loop.revokeApproval`, `loop.reportToInbox`,
`options.agentSendHold` (1 to 60 minutes), `options.agentSendingPaused`, and the `commitment.*`
commands. `mailcraft-cli commands` lists each with its parameters. `loop.approve` takes the
message's `subject` and `body` as you revised them, and the `revision` you read (`loop.list`
gives it): an approval for another revision is refused.
