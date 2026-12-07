const element = (id) => document.getElementById(id);
async function update(command = "status") {
    try {
        const state = await chrome.runtime.sendMessage({command});
        element("share").hidden = state.active;
        element("pause").hidden = !state.attached;
        element("disconnect").hidden = !state.active;
        element("pause").textContent = state.paused ? "Return control to chat" : "Take control";
        element("pair").hidden = !state.code;
        element("code").value = state.code || "";
        element("status").textContent = state.error || (state.attached
            ? (state.paused ? "You control this tab. " : "MailCraft controls this tab. ") + "Chat " + state.chat + " · " + state.origin
            : state.active ? "Enter the code in the MailCraft chat you want to connect." : "Choose Share this tab to connect it to one MailCraft chat.");
    } catch {
        element("status").textContent = "MailCraft tab sharing is unavailable.";
    }
}
for (const id of ["share","pause","disconnect"]) element(id).onclick = () => update(id);
element("code").onclick = () => element("code").select();
chrome.runtime.onMessage.addListener((message) => {
    if (message.changed) update();
});
update();
