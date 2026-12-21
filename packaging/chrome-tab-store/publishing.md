# Publishing MailCraft Chrome control: what the owner decides and does

Nothing has been published, no developer account created and nothing paid. These are the steps if
the owner decides to publish; each is theirs.

## Build the package

```sh
packaging/chrome-tab-store/package.sh            # dist/chrome-store/mailcraft-chrome-control-<version>.zip
```

The zip is the extension from `packaging/chrome-tab/` without the `key` in its manifest (the store
refuses one) and with MailCraft's icon. `listing.md` beside it holds the listing text, the
permission justifications and the privacy answers.

## The store's extension ID

The store gives the extension its own ID, unlike the unpacked one, whose ID comes from the `key`.
MailCraft's native host must then accept both:

1. After the first upload, copy the ID from the store's dashboard (32 letters a to p).
2. Build MailCraft with it: `MAILCRAFT_CHROME_STORE_ID=<id>` in the build's environment
   (`apps/mailcraft-cli/src/bin/mailcraft-chrome-host.rs`). The host then takes the store's
   extension and the unpacked one, and `--register-profile` writes both into
   `allowed_origins`.
3. Anyone who registered the host before runs `--register-profile` again: an existing
   registration that differs isn't replaced, so they remove
   `NativeMessagingHosts/org.mailcraft.chrome_tab.json` first.

## Chrome Web Store, unlisted

- A Chrome Web Store developer account (a Google account and a one-time registration fee).
- Upload the zip, fill in the listing from `listing.md`, and set **Visibility** to **Unlisted**:
  the extension is reviewed as any other, but only people with its link can find and install it.
- The review checks the permission justifications and the privacy answers; `scripting` with
  broad host access often takes longer to review.

## Firefox (addons.mozilla.org), unlisted

Firefox doesn't take this package as it is: it needs its own manifest and the host its own
registration (issue #194; `packaging/chrome-tab/README.md` lists what). Once those exist:

- An addons.mozilla.org account (free).
- Submit the add-on as **On your own** (self-distributed): Mozilla signs it, it isn't listed, and
  the signed `.xpi` is shared by its link. Automated review only, unless it's picked for a manual
  one.
