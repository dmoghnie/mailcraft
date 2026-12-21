const element = (id) => document.getElementById(id);
const ACCESS = {origins:["https://*/*"]};
function said(state) {
    if (state.error) return state.error;
    if (state.attached) {
        const tabs = state.driven === 1 ? " It is using 1 tab." : state.driven > 1 ? " It is using " + state.driven + " tabs." : "";
        return (state.paused ? "You control Chrome. Return control to let MailCraft chat “" + state.chat + "” go on." :
            "MailCraft chat “" + state.chat + "” can use Chrome, site by site." + tabs);
    }
    if (state.asked) return "Allow Chrome in the MailCraft chat that should use it.";
    if (state.active) return "Asking MailCraft…";
    return "Choose Connect to let one MailCraft chat use this Chrome profile.";
}
async function update(command = "status") {
    try {
        const state = await chrome.runtime.sendMessage({command});
        element("connect").hidden = state.attached;
        element("pause").hidden = !state.attached;
        element("disconnect").hidden = !state.active;
        element("pause").textContent = state.paused ? "Return control" : "Take control";
        element("status").textContent = said(state);
    } catch {
        element("status").textContent = "MailCraft Chrome control is unavailable.";
    }
}
// Chrome asks for access to HTTPS sites only from a click, so it is asked here, not in the worker.
element("connect").onclick = async () => {
    let granted = false;
    try { granted = await chrome.permissions.request(ACCESS); } catch { granted = false; }
    if (!granted) {
        element("status").textContent = "MailCraft needs access to your HTTPS sites to use your tabs. Choose Connect and allow it.";
        return;
    }
    update("connect");
};
for (const id of ["pause","disconnect"]) element(id).onclick = () => update(id);
chrome.runtime.onMessage.addListener((message) => {
    if (message.changed) update();
});
update();
