//! Anthropic's standard first-party input prices, which the cache alarm needs
//! to price a cache rewrite. Fast mode and partner platforms cost more.

/// Base input price in dollars per million tokens for a prompt of
/// `prompt_tokens`. `None` for a model not in the table.
pub fn input_usd_per_mtok(model: &str, prompt_tokens: u64) -> Option<f64> {
    // Longer ids first, so "claude-opus-5-5" does not match "claude-opus-5".
    const PRICES: [(&str, f64); 14] = [
        ("claude-fable-5-2", 8.0),
        ("claude-mythos-5-2", 8.0),
        ("claude-fable-5-1", 10.0),
        ("claude-mythos-5-1", 10.0),
        ("claude-fable-5", 10.0),
        ("claude-opus-5-5", 4.0),
        ("claude-opus-5", 5.0),
        ("claude-opus-4-8", 5.0),
        ("claude-opus-4-7", 5.0),
        ("claude-opus-4-6", 5.0),
        ("claude-sonnet-5-5", 2.0),
        ("claude-sonnet-5", 2.0),
        ("claude-sonnet-4-6", 3.0),
        ("claude-haiku-4-5", 1.0),
    ];
    if model.starts_with("claude-haiku-5-5") {
        // Haiku 5.5 has a second rate card for prompts over 100k tokens.
        return Some(if prompt_tokens > 100_000 { 0.5 } else { 0.1 });
    }
    PRICES.iter().find(|(id, _)| model.starts_with(id)).map(|&(_, price)| price)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_longest_id_and_the_haiku_rate_cards() {
        assert_eq!(input_usd_per_mtok("claude-opus-5-5", 1), Some(4.0));
        assert_eq!(input_usd_per_mtok("claude-opus-5", 1), Some(5.0));
        assert_eq!(input_usd_per_mtok("claude-haiku-4-5-20251001", 1), Some(1.0));
        assert_eq!(input_usd_per_mtok("claude-haiku-5-5", 100_000), Some(0.1));
        assert_eq!(input_usd_per_mtok("claude-haiku-5-5", 100_001), Some(0.5));
        assert_eq!(input_usd_per_mtok("gpt-9", 1), None);
    }
}
