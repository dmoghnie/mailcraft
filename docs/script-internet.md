# What a saved script may reach on the internet

A script MailCraft's AI wrote, and you approved and kept, can ask an HTTPS service for
something with `http()`. This page says when such a request goes, and when it's refused.
Scripts that drive a browser page follow the same rules, with one more of their own.

## The checks, in order

A request goes only when every one of these holds.

1. **The script is kept, approved and on.** A script the model has just written can't make a
   request. It proposes itself to be kept; once you approve it, it runs as a tool of its own
   and may ask.
2. **Arriving mail didn't start the run.** An automation that starts when a message arrives
   makes no web request and opens no browser page, whatever else is allowed. A sender must
   not be able to make MailCraft call a service by writing to you.
3. **No account the script can read is set to Local models.** A web service is somewhere your
   mail could go, just as a cloud model is. So while the script's model may read an account
   whose mail may go to local models only, its requests are stopped. Set the account to
   **Any model** to let the script use it, or to **Off** for a lookup that needs no mail
   (AI settings › Accounts › Whose mail may go to a model).
4. **Internet access for scripts is on.** AI settings › Assistant › Scripts. It's off until
   you turn it on.
5. **Its agent has the web.** In a conversation of an agent you made, the agent needs its
   Web grant. The built-in Assistant has it, and so does an agent made for an automation you
   had before agents came.
6. **The address is HTTPS, on a public host.** Addresses on this computer or your own network
   are refused. A redirect isn't followed: the script is given it, and asking the new address
   goes through every check again.
7. **The host isn't one you blocked.** See below.
8. **A plugin's script stays within its plugin's hosts.** See below.

What's kept of a request is the script's name, the host, the time, how it ended and the
sizes. Never the address's path or query, its headers or what was sent or received.

## Blocked domains

AI settings › Assistant › Scripts has a list of domains scripts may not ask.

- **An empty list blocks nothing.** With internet access on and no domain listed, a script may
  ask any public HTTPS host.
- **A domain covers its subdomains.** With `tracker.example` listed, a request to
  `tracker.example` and one to `api.tracker.example` are both refused. A request to
  `othertracker.example` goes: it's another domain that only ends the same.
- **An address given as numbers is matched whole.** `203.0.113.7` listed blocks that address
  alone.

A script whose request is refused is told the host is blocked, and so is the model. Nothing
is sent.

The same list keeps MailCraft's AI from reading those sites in a browser page, in Chrome and
on the web.

## A plugin's own hosts

A script that came with a plugin can ask only the hosts the plugin's permissions name, which
you saw when you added it, each by its exact name. This narrows what the general setting
allows; it never widens it.

For a plugin that names `api.scans.example`:

| The script asks | With nothing blocked | With `scans.example` blocked |
|---|---|---|
| `https://api.scans.example/items` | goes | refused: you blocked it |
| `https://files.scans.example/a.pdf` | refused: not one of the plugin's hosts | refused |
| `https://elsewhere.example/` | refused: not one of the plugin's hosts | refused |

A plugin's script also can't call MCP servers or ask a model, and reads mail only of the
accounts the plugin was given.

A script you kept yourself has no such list: it may ask any public HTTPS host you haven't
blocked.

## What an organisation can set

Nothing yet. The organisation profile ([organisations.md](organisations.md)) has no setting
for scripts' internet access or blocked domains: each person sets their own.

## Browser pages

A script that opens a browser page needs everything above, and the local browser turned on in
AI settings. You can take a script's browser access away in a chat; it's refused there from
then on.
