//! 大小写不敏感的极简子序列模糊匹配，命令面板、弹窗、文件引用与会话选择统一复用。

fn lowered(text: &str) -> Vec<char> {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// 子序列匹配并打分（越高越优）：前缀、词首与连续命中获得奖励，跨字符间隙扣分。
/// 空查询匹配任意目标并返回 `0`；不匹配返回 `None`。
pub fn fuzzy_match(query: &str, target: &str) -> Option<i32> {
    let query_chars = lowered(query.trim());
    if query_chars.is_empty() {
        return Some(0);
    }
    let target_chars = lowered(target);
    let mut query_index = 0usize;
    let mut previous_match: Option<usize> = None;
    let mut first_match = 0usize;
    let mut score = 0i32;
    for (index, character) in target_chars.iter().enumerate() {
        if character != &query_chars[query_index] {
            continue;
        }
        if query_index == 0 {
            first_match = index;
            if index == 0 {
                score += 30;
            }
        } else if let Some(previous) = previous_match {
            if index == previous + 1 {
                score += 14;
            } else {
                score -= (index - previous - 1).min(8) as i32;
            }
        }
        let word_start = index == 0 || !target_chars[index - 1].is_alphanumeric();
        if word_start {
            score += 10;
        }
        score += 2;
        previous_match = Some(index);
        query_index += 1;
        if query_index == query_chars.len() {
            if target_chars.starts_with(&query_chars) {
                score += 20;
            }
            score -= first_match.min(6) as i32;
            return Some(score);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::fuzzy_match;

    #[test]
    fn prefix_word_start_and_subsequence_order_are_scored() {
        assert!(fuzzy_match("", "anything") == Some(0));
        assert!(fuzzy_match("open", "Open Directory") > fuzzy_match("open", "x o p e n"));
        assert!(fuzzy_match("srch", "Search sessions").is_some());
        assert_eq!(fuzzy_match("zzz", "Search sessions"), None);
        assert!(fuzzy_match("模型", "选择模型").is_some());
    }

    #[test]
    fn earlier_and_contiguous_matches_rank_higher() {
        let exact = fuzzy_match("fork", "fork session").unwrap();
        let scattered = fuzzy_match("fork", "f-o-r-k").unwrap();
        assert!(exact > scattered);
        assert!(fuzzy_match("FORK", "fork session").is_some());
    }
}
