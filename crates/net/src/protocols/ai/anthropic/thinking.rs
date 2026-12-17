//! How much a Claude model thinks, told it as its generation takes it. Claude's models differ:
//! the newest think whether asked or not, refuse to be told not to (`thinking: disabled` is a 400
//! on Claude Opus 5.5, Sonnet 5.5, Fable and Mythos), and send their thinking empty unless asked
//! for a summary (`display`); Claude 4.6 to 4.8 think only when asked (`adaptive`); older ones
//! take neither. So the model's name is read for its family and version, and a model that isn't
//! named as Claude's (a server elsewhere that speaks the format) is told as before: a level as the
//! effort, off as thinking turned off.

use serde_json::{Value, json};

use mailcraft_model::AiEffort;

/// What a Claude model takes, by its family and version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Takes {
    /// It's Claude's, and known: what follows holds. Otherwise, nothing more is known.
    claude: bool,
    /// `thinking: adaptive`, and `display` with it (Claude 4.6 and later).
    adaptive: bool,
    /// It thinks when not told (Claude Opus 5 and Sonnet 5 on, Haiku 5.5, Fable, Mythos).
    thinks_unasked: bool,
    /// `thinking: disabled`.
    disabled: bool,
    /// `thinking: between_tools`, its way of thinking least (Claude Sonnet 5.5).
    between_tools: bool,
    /// The `xhigh` effort (Claude 4.7 and later; 4.6 goes from high to max).
    xhigh: bool,
    /// `output_config.effort` at all (Claude Opus 4.5, and every model from 4.6): Sonnet 4.5,
    /// Haiku 4.5 and older ones refuse it, a 400.
    effort: bool,
}

/// What `model` takes, read from its name wherever the name is (`claude-opus-5-5`,
/// `anthropic.claude-sonnet-4-6`, `claude-haiku-4-5@20251001`).
pub(super) fn takes(model: &str) -> Takes {
    let lower = model.to_ascii_lowercase();
    let Some(at) = lower.find("claude-") else { return Takes::default() };
    let mut words = lower.get(at + "claude-".len()..).unwrap_or_default().split(['-', '@', '.', ':']);
    let family = words.next().unwrap_or_default();
    // Two short numbers after the family are its version; a date is none.
    let number = |w: Option<&str>| w.filter(|w| (1..=2).contains(&w.len())).and_then(|w| w.parse::<u32>().ok());
    let major = number(words.next());
    let minor = major.and_then(|_| number(words.next())).unwrap_or(0);
    let version = major.map(|m| (m, minor));
    let at_least = |v: (u32, u32)| version.is_some_and(|have| have >= v);
    let claude = Takes { claude: true, ..Takes::default() };
    match family {
        "fable" | "mythos" => Takes { adaptive: true, thinks_unasked: true, xhigh: true, effort: true, ..claude },
        "opus" | "sonnet" | "haiku" if version.is_some() => {
            let haiku = family == "haiku";
            // Haiku's first that thinks so is 5.5; Opus and Sonnet think so from 5.
            let unasked = if haiku { at_least((5, 5)) } else { at_least((5, 0)) };
            Takes {
                adaptive: at_least((4, 6)),
                thinks_unasked: unasked,
                // Refused from 5.5, but by Haiku, which keeps it.
                disabled: haiku || !at_least((5, 5)),
                between_tools: family == "sonnet" && at_least((5, 5)),
                xhigh: at_least((4, 7)),
                effort: at_least((4, 6)) || (family == "opus" && at_least((4, 5))),
                ..claude
            }
        }
        // Older names (`claude-3-5-sonnet`), their version first: none of the above.
        _ if family.parse::<u32>().is_ok() => claude,
        _ => Takes::default(),
    }
}

/// `body` told how much `model` thinks: `effort`, or as the model does when none.
pub(super) fn tell(body: &mut Value, model: &str, effort: Option<AiEffort>) {
    let t = takes(model);
    // Thinking summed up for the person to read: these models send it empty unless asked.
    let thinking = json!({"type": "adaptive", "display": "summarized"});
    match effort {
        None if t.adaptive && t.thinks_unasked => body["thinking"] = thinking,
        None => {}
        Some(AiEffort::Off) if !t.claude || t.disabled => body["thinking"] = json!({"type": "disabled"}),
        Some(AiEffort::Off) if t.between_tools => body["thinking"] = json!({"type": "between_tools"}),
        // A model that can't be told not to think is asked to think least.
        Some(AiEffort::Off) => body["output_config"] = json!({"effort": AiEffort::Low.code()}),
        Some(e) if t.adaptive => {
            let e = if t.xhigh || e != AiEffort::XHigh { e } else { AiEffort::High };
            body["thinking"] = thinking;
            body["output_config"] = json!({"effort": e.code()});
        }
        // An older Claude goes no higher than high, and one before Opus 4.5 takes no effort
        // (it thinks only given a budget of its own); another server's model is told as asked.
        Some(e) if t.claude && t.effort => body["output_config"] = json!({"effort": e.at_most_high().code()}),
        Some(_) if t.claude => {}
        Some(e) => body["output_config"] = json!({"effort": e.code()}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_models_name_says_what_it_takes() {
        let opus55 = takes("claude-opus-5-5");
        assert!(opus55.adaptive && opus55.thinks_unasked && !opus55.disabled && opus55.xhigh && !opus55.between_tools);
        let sonnet55 = takes("us.anthropic.claude-sonnet-5-5");
        assert!(sonnet55.between_tools && !sonnet55.disabled && sonnet55.thinks_unasked);
        let opus5 = takes("claude-opus-5");
        assert!(opus5.disabled && opus5.thinks_unasked && opus5.adaptive);
        let opus48 = takes("claude-opus-4-8");
        assert!(opus48.adaptive && !opus48.thinks_unasked && opus48.disabled && opus48.xhigh);
        let sonnet46 = takes("anthropic.claude-sonnet-4-6");
        assert!(sonnet46.adaptive && !sonnet46.xhigh && sonnet46.disabled);
        let haiku55 = takes("claude-haiku-5-5");
        assert!(haiku55.thinks_unasked && haiku55.disabled && haiku55.adaptive);
        let haiku45 = takes("claude-haiku-4-5@20251001");
        assert!(haiku45.claude && !haiku45.adaptive && haiku45.disabled && !haiku45.effort);
        assert!(takes("claude-opus-4-5").effort && !takes("claude-sonnet-4-5").effort);
        assert!(opus55.effort && sonnet46.effort && takes("claude-fable-5-2").effort);
        assert!(takes("claude-fable-5-2").thinks_unasked && !takes("claude-mythos-5-1").disabled);
        assert!(takes("claude-3-5-sonnet-20241022").claude && !takes("claude-3-5-sonnet-20241022").adaptive);
        assert_eq!(takes("small-model"), Takes::default());
        // A newer version than any known takes what the newest do.
        assert!(!takes("claude-opus-6").disabled && takes("claude-opus-6").thinks_unasked);
    }
}
