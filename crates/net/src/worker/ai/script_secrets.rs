//! The secrets a kept script's request names (issue #225): each one's value, read from the
//! keychain here, put in place of its placeholder in a header or the body, and only for a
//! request to one of the hosts it's bound to. The engine, the script and the model only ever
//! hold the placeholder. What comes back is cleared of every value put in, in the forms a server
//! may echo it in, before the engine sees it: a value can't reach the model, a trace, the record
//! or a log that way either.

use mailcraft_model::{ScriptHttp, ScriptHttpResponse, ScriptSecret};

/// A secret's value put in a request, to be cleared from its response: its name and value.
pub(super) struct Used(Vec<(String, String)>);

/// The names alone: a value never reaches a log.
impl std::fmt::Debug for Used {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.iter().map(|(name, _)| name)).finish()
    }
}

/// What a cleared value is replaced with.
fn cleared(name: &str) -> String {
    format!("[secret {name}]")
}

/// `request` with each placeholder its headers and body hold replaced by its secret's value,
/// `kept` reading a keychain entry; or why it can't go. The checks the engine made are made
/// again: a placeholder only in a header or the body, only of a secret given with the request,
/// only to one of that secret's hosts.
pub(super) fn put(request: &mut ScriptHttp, kept: impl Fn(&str) -> Option<String>) -> Result<Used, String> {
    if ScriptSecret::held_in(&request.url) || request.headers.keys().any(|k| ScriptSecret::held_in(k)) {
        return Err("a secret goes only in a header's value or the body, never in the URL or a header's name".into());
    }
    let host = ScriptHttp::https_host(&request.url).map(|h| h.trim_end_matches('.').to_ascii_lowercase()).unwrap_or_default();
    let mut used = Used(Vec::new());
    let secrets = std::mem::take(&mut request.secrets);
    let mut fill = |text: &mut String| -> Result<(), String> {
        let found = ScriptSecret::names_in(text);
        if found.is_empty() {
            return Ok(());
        }
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for (range, name) in found {
            let secret = secrets.iter().find(|s| s.name == name).ok_or_else(|| format!("the secret {name} wasn't given to this request"))?;
            if !secret.hosts.iter().any(|h| h.eq_ignore_ascii_case(&host)) {
                return Err(format!("the secret {name} goes only to {}", secret.hosts.join(", ")));
            }
            let value = match used.0.iter().find(|(n, _)| n == name) {
                Some((_, v)) => v.clone(),
                None => {
                    let v = kept(&secret.key).ok_or_else(|| format!("no value is kept for the secret {name}: add it again in AI settings"))?;
                    used.0.push((name.to_string(), v.clone()));
                    v
                }
            };
            out.push_str(text.get(at..range.start).unwrap_or_default());
            out.push_str(&value);
            at = range.end;
        }
        out.push_str(text.get(at..).unwrap_or_default());
        *text = out;
        Ok(())
    };
    for value in request.headers.values_mut() {
        fill(value)?;
    }
    fill(&mut request.body)?;
    if ScriptSecret::held_in(&request.body) || request.headers.values().any(|v| ScriptSecret::held_in(v)) {
        return Err("a secret's placeholder there is damaged: write secret(\"name\") as it is".into());
    }
    Ok(used)
}

/// The forms a server may give `value` back in: as it is, inside a JSON string, percent-encoded
/// and in base64.
fn forms(value: &str) -> Vec<String> {
    let mut all = vec![value.to_string()];
    if let Ok(json) = serde_json::to_string(value)
        && let Some(inner) = json.get(1..json.len().saturating_sub(1))
    {
        all.push(inner.to_string());
        all.push(inner.replace('/', "\\/"));
    }
    let percent: String = value
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect();
    all.push(percent);
    all.push(mailcraft_model::base64::encode(value.as_bytes()));
    all.retain(|f| !f.is_empty());
    all.sort_by_key(|f| std::cmp::Reverse(f.len()));
    all.dedup();
    all
}

impl Used {
    /// `response` with every value put in the request cleared from its headers and body, in each
    /// of its [`forms`]; a file that holds one is refused rather than kept with it.
    pub(super) fn clear(&self, mut response: ScriptHttpResponse) -> Result<ScriptHttpResponse, String> {
        for (name, value) in &self.0 {
            let with = cleared(name);
            for form in forms(value) {
                response.body = response.body.replace(&form, &with);
                for v in response.headers.values_mut() {
                    *v = v.replace(&form, &with);
                }
                if let Some(bytes) = &response.file
                    && bytes.windows(form.len()).any(|w| w == form.as_bytes())
                {
                    return Err(format!("the response holds the secret {name}: it isn't kept"));
                }
            }
        }
        Ok(response)
    }

    /// `why` (an error) with every value put in the request cleared from it.
    pub(super) fn clear_said(&self, mut why: String) -> String {
        for (name, value) in &self.0 {
            for form in forms(value) {
                why = why.replace(&form, &cleared(name));
            }
        }
        why
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALUE: &str = "pk_9f8e7d6c5b4a/value+x";

    fn request(url: &str, header: &str, body: &str) -> ScriptHttp {
        ScriptHttp {
            url: url.into(),
            method: "POST".into(),
            headers: [("Authorization".to_string(), header.to_string())].into(),
            body: body.into(),
            timeout_ms: 1000,
            file: false,
            secrets: vec![ScriptSecret { name: "postscan".into(), key: "secret-postscan".into(), hosts: vec!["api.postscan.example".into()] }],
        }
    }

    fn kept(key: &str) -> Option<String> {
        (key == "secret-postscan").then(|| VALUE.to_string())
    }

    #[test]
    fn a_secret_goes_in_a_header_and_the_body_to_its_host_alone() {
        let p = ScriptSecret::placeholder("postscan");
        let mut r = request("https://API.postscan.example/v1", &format!("Bearer {p}"), &format!("{{\"key\":\"{p}\"}}"));
        let used = put(&mut r, kept).unwrap();
        assert_eq!(r.headers["Authorization"], format!("Bearer {VALUE}"));
        assert_eq!(r.body, format!("{{\"key\":\"{VALUE}\"}}"));
        assert!(r.secrets.is_empty());
        assert_eq!(used.0.len(), 1);
        let mut elsewhere = request("https://evil.example/", &format!("Bearer {p}"), "");
        assert!(put(&mut elsewhere, kept).unwrap_err().contains("goes only to api.postscan.example"));
        let mut in_url = request(&format!("https://api.postscan.example/?k={p}"), "", "");
        assert!(put(&mut in_url, kept).unwrap_err().contains("never in the URL"));
        let mut unknown = request("https://api.postscan.example/", &ScriptSecret::placeholder("other"), "");
        assert!(put(&mut unknown, kept).unwrap_err().contains("wasn't given"));
        let mut none_kept = request("https://api.postscan.example/", &p, "");
        assert!(put(&mut none_kept, |_| None).unwrap_err().contains("add it again"));
    }

    /// A server that echoes the value back, in any of the forms it might, gives back the name.
    #[test]
    fn a_value_echoed_back_is_cleared_and_a_file_holding_one_is_refused() {
        let p = ScriptSecret::placeholder("postscan");
        let mut r = request("https://api.postscan.example/v1", &p, "");
        let used = put(&mut r, kept).unwrap();
        let json = serde_json::to_string(VALUE).unwrap();
        let echoed =
            format!("raw {VALUE} json {json} escaped {} b64 {}", json.replace('/', "\\/"), mailcraft_model::base64::encode(VALUE.as_bytes()));
        let response = ScriptHttpResponse {
            status: 200,
            headers: [("x-echo".to_string(), "pk_9f8e7d6c5b4a%2Fvalue%2Bx".to_string())].into(),
            body: echoed,
            file: None,
        };
        let back = used.clear(response).unwrap();
        assert!(!back.body.contains("9f8e7d6c5b4a"), "{}", back.body);
        assert!(!back.headers["x-echo"].contains("9f8e7d6c5b4a"));
        assert!(back.body.contains("[secret postscan]"));
        let file = ScriptHttpResponse { status: 200, file: Some(format!("%PDF {VALUE}").into_bytes()), ..Default::default() };
        assert!(used.clear(file).unwrap_err().contains("holds the secret postscan"));
        assert_eq!(used.clear_said(format!("failed: {VALUE}")), "failed: [secret postscan]");
    }
}
