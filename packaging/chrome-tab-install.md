# Share a Chrome tab with a MailCraft chat on macOS

Install MailCraft in its permanent location before registering the helper. Chrome keeps the helper’s absolute path. The steps below assume MailCraft is in Applications.

1. In the Chrome profile you want to use, open `chrome://version` and look at **Profile Path**. Use its parent directory as the Chrome user-data directory. For example, if the profile path ends in `/Chrome/Default`, use the path ending in `/Chrome`. Chrome shares native host registration among profiles in that directory.
2. Run the following command, replacing the quoted example path with that user-data directory.

   ```sh
   /Applications/MailCraft.app/Contents/Helpers/mailcraft-chrome-host --register-profile "/absolute/path/to/Chrome"
   ```

3. Open `chrome://extensions` in the profile where you want to share a tab. Enable **Developer mode**, choose **Load unpacked**, and select `/Applications/MailCraft.app/Contents/Resources/chrome-tab`. In the macOS folder picker, press Command–Shift–G to enter the path.
4. On the HTTPS tab you intend to share, open **MailCraft tab sharing** and choose **Share this tab**. Enter the pairing code in the desired MailCraft chat. The code can be claimed once and expires after two minutes.
5. Use **Take control** to pause agent access. Use **Disconnect** to end sharing. Closing the shared tab also ends its grant.

The chat can read the page title, URL, or text of a visible element you specify, click a visible control, and navigate within the same origin. Loading a new document ends the grant. Share the next page to continue.

To remove the integration, remove **MailCraft tab sharing** in Chrome’s Extensions page and remove `NativeMessagingHosts/org.mailcraft.chrome_tab.json` from the user-data directory you used above. Remove that registration only if the other profiles sharing this directory no longer need it.
