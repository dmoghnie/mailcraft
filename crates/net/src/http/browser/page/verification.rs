//! A verification notice is a reason to hand the current page to its user.
use super::*;

impl Page {
    pub(in crate::http::browser) fn verification_status(&mut self, deadline: Instant) -> Result<Value> {
        // Check known interstitial routes and short titles or headings. Article text and hidden form
        // widgets often mention verification on otherwise usable pages.
        let expression = r#"(async () => {
            const navigation = performance.getEntriesByType('navigation')[0];
            if (document.readyState === 'loading' || (document.readyState === 'interactive' && navigation?.domContentLoadedEventStart === 0)) {
                await new Promise(resolve => document.addEventListener('DOMContentLoaded', resolve, {once:true}));
            }
            if (location.origin === 'https://www.google.com' && location.pathname === '/sorry/index') return true;
            const matches = value => /^(?:(?:please )?(?:verify|prove|confirm) (?:that )?(?:you are|you['’]re) (?:a )?human(?: by completing the action below)?|human verification|are you a human)[.!?]?$/i.test((value || '').trim());
            const heading = document.querySelector('h1');
            return matches(document.title) || !!(heading && heading.checkVisibility() && matches(heading.innerText));
        })()"#;
        let found = self.evaluate(expression, deadline)?.as_bool().ok_or_else(invalid)?;
        Ok(if found { Value::Bool(true) } else { Value::Null })
    }
}
