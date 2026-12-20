# Let a MailCraft chat use Chrome on macOS

Install MailCraft in its permanent location before registering the helper. Chrome keeps the helper’s absolute path. The steps below assume MailCraft is in Applications.

1. In the Chrome profile you want to use, open `chrome://version` and look at **Profile Path**. Use its parent directory as the Chrome user-data directory. For example, if the profile path ends in `/Chrome/Default`, use the path ending in `/Chrome`. Chrome shares native host registration among profiles in that directory.
2. Run the following command, replacing the quoted example path with that user-data directory.

   ```sh
   /Applications/MailCraft.app/Contents/Helpers/mailcraft-chrome-host --register-profile "/absolute/path/to/Chrome"
   ```

3. Open `chrome://extensions` in that profile. Enable **Developer mode**, choose **Load unpacked**, and select `/Applications/MailCraft.app/Contents/Resources/chrome-tab`. In the macOS folder picker, press Command–Shift–G to enter the path. Chrome says the extension can read your browsing history: it lists your tabs’ sites and titles for the chat. If you loaded an earlier version, choose **Reload** on its card instead (this version asks for Chrome’s downloads permission too, to fetch files for the chat).
4. Open **MailCraft Chrome control** from the toolbar and choose **Connect**. The first time, Chrome asks to let the extension read and change your data on all HTTPS sites: allow it, or MailCraft can’t use your tabs. MailCraft must be running (not the sample mailbox). In the MailCraft chat that should use Chrome, with Chrome chosen as that chat’s browser, choose **Allow** where it says **Chrome wants to connect**; MailCraft also says so in Activity. **Deny**, or no answer within two minutes, ends the request, and the extension says why. MailCraft takes the connection only from this helper, run by the same user, through a socket in its data folder that only that user can reach.
5. The first time the chat uses a site, MailCraft asks you in the chat; after that it uses that site without asking until Chrome disconnects. Tabs it has used show **ON** on the extension’s icon. Use **Take control** to pause it, and **Disconnect** to end the connection. Quitting MailCraft ends it too. To use Chrome in another chat, choose **Use Chrome here** in that chat; the sites approved in the first chat aren’t carried over.

The chat can list your HTTPS tabs, open an HTTPS page in a new background tab, read a tab’s title, address or the text of a visible element, click a visible control, and go to another HTTPS page. It can also download a file into the chat (Chrome deletes its own copy afterwards) and put one of the chat’s files into a page’s file field or drop area, on sites approved in the chat; **AI settings › Always allowed › Chrome** says whether those run unasked, are asked each time, or are off. It can’t submit forms, use password fields, or follow links that open another site or window. Domains blocked for scripts in AI settings are never listed or used.

To remove the integration, remove **MailCraft Chrome control** in Chrome’s Extensions page and remove `NativeMessagingHosts/org.mailcraft.chrome_tab.json` from the user-data directory you used above. Remove that registration only if the other profiles sharing this directory no longer need it. To take back the access to HTTPS sites alone, open the extension’s **Details** and turn off its site access.
