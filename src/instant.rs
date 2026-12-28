//! Exact, low-risk commands that do not need a model.
//!
//! Input is normalised only for surrounding/repeated whitespace, ASCII case, and sentence-ending punctuation. Anything with an extra
//! clause, a different wording, or an application outside the fixed allowlist is left to the normal model path.
use crate::action::Action;

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Stable identifier for telemetry.
    pub rule: &'static str,
    /// Short label for the local status display.
    pub label: &'static str,
    pub action: Action,
}

#[derive(Clone, Copy)]
enum Target {
    Hotkey(&'static str),
    App(&'static str),
}

struct Rule {
    id: &'static str,
    label: &'static str,
    target: Target,
    phrases: &'static [&'static str],
}

const RULES: &[Rule] = &[
    Rule {
        id: "tab.next",
        label: "下一标签页",
        target: Target::Hotkey("ctrl+tab"),
        phrases: &["下一标签页", "下一个标签页", "next tab"],
    },
    Rule {
        id: "tab.previous",
        label: "上一标签页",
        target: Target::Hotkey("ctrl+shift+tab"),
        phrases: &["上一标签页", "上一个标签页", "previous tab", "prev tab"],
    },
    Rule {
        id: "tab.new",
        label: "新建标签页",
        target: Target::Hotkey("ctrl+t"),
        phrases: &["新标签页", "新建标签页", "打开新标签页", "new tab", "open new tab", "open a new tab"],
    },
    Rule {
        id: "page.reload",
        label: "刷新页面",
        target: Target::Hotkey("ctrl+r"),
        phrases: &["刷新", "刷新页面", "重新加载", "重新加载页面", "reload", "reload page", "refresh", "refresh page"],
    },
    Rule {
        id: "edit.undo",
        label: "撤销",
        target: Target::Hotkey("ctrl+z"),
        phrases: &["撤销", "undo"],
    },
    Rule {
        id: "edit.redo",
        label: "重做",
        target: Target::Hotkey("ctrl+y"),
        phrases: &["重做", "redo"],
    },
    Rule {
        id: "page.find",
        label: "页面查找",
        target: Target::Hotkey("ctrl+f"),
        phrases: &["页面查找", "页内查找", "查找页面", "在当前页面查找", "page find", "find on page", "find in page"],
    },
    Rule {
        id: "zoom.in",
        label: "放大",
        target: Target::Hotkey("ctrl+="),
        phrases: &["放大", "放大页面", "放大网页", "zoom in"],
    },
    Rule {
        id: "zoom.out",
        label: "缩小",
        target: Target::Hotkey("ctrl+-"),
        phrases: &["缩小", "缩小页面", "缩小网页", "zoom out"],
    },
    Rule {
        id: "zoom.reset",
        label: "重置缩放",
        target: Target::Hotkey("ctrl+0"),
        phrases: &["重置缩放", "恢复缩放", "实际大小", "reset zoom", "zoom reset", "actual size"],
    },
    Rule {
        id: "history.previous",
        label: "上一页",
        target: Target::Hotkey("alt+left"),
        phrases: &["上一页", "后退一页", "previous page", "page back"],
    },
    Rule {
        id: "history.next",
        label: "下一页",
        target: Target::Hotkey("alt+right"),
        phrases: &["下一页", "前进一页", "next page", "page forward"],
    },
    Rule {
        id: "app.notepad",
        label: "打开记事本",
        target: Target::App("记事本"),
        phrases: &["打开记事本", "启动记事本", "open notepad", "launch notepad"],
    },
    Rule {
        id: "app.calculator",
        label: "打开计算器",
        target: Target::App("计算器"),
        phrases: &["打开计算器", "启动计算器", "open calculator", "launch calculator"],
    },
    Rule {
        id: "app.file_explorer",
        label: "打开文件资源管理器",
        target: Target::App("文件资源管理器"),
        phrases: &["打开文件资源管理器", "启动文件资源管理器", "打开资源管理器", "open file explorer", "open explorer"],
    },
    Rule {
        id: "app.paint",
        label: "打开画图",
        target: Target::App("画图"),
        phrases: &["打开画图", "打开画图工具", "启动画图", "open paint", "launch paint"],
    },
    Rule {
        id: "app.edge",
        label: "打开 Microsoft Edge",
        target: Target::App("Microsoft Edge"),
        phrases: &["打开edge", "打开微软浏览器", "open edge", "open microsoft edge"],
    },
    Rule {
        id: "app.chrome",
        label: "打开 Google Chrome",
        target: Target::App("Google Chrome"),
        phrases: &["打开chrome", "打开谷歌浏览器", "open chrome", "open google chrome"],
    },
];

/// Only sentence-ending punctuation is discarded. Internal punctuation remains and therefore cannot match.
const SENTENCE_END: &[char] = &['。', '.', '!', '！', '?', '？', '…'];

fn normalize(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.trim_end_matches(|c: char| c.is_whitespace() || SENTENCE_END.contains(&c)).to_ascii_lowercase()
}

pub fn parse(text: &str) -> Option<Plan> {
    let words = normalize(text);
    if words.is_empty() {
        return None;
    }
    RULES.iter().find(|r| r.phrases.contains(&words.as_str())).map(|r| {
        let action = match r.target {
            Target::Hotkey(keys) => Action::Hotkey { keys: keys.into() },
            Target::App(name) => Action::OpenApp { name: name.into() },
        };
        Plan { rule: r.id, label: r.label, action }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(keys: &str) -> Action {
        Action::Hotkey { keys: keys.into() }
    }

    fn app(name: &str) -> Action {
        Action::OpenApp { name: name.into() }
    }

    #[test]
    fn exact_commands_map_to_fixed_actions() {
        let cases = [
            ("下一标签页", key("ctrl+tab")),
            ("Next Tab!", key("ctrl+tab")),
            ("上一个标签页。", key("ctrl+shift+tab")),
            ("previous tab", key("ctrl+shift+tab")),
            ("新建标签页", key("ctrl+t")),
            ("open a new tab.", key("ctrl+t")),
            ("刷新", key("ctrl+r")),
            ("  RELOAD   PAGE！ ", key("ctrl+r")),
            ("撤销", key("ctrl+z")),
            ("undo.", key("ctrl+z")),
            ("重做", key("ctrl+y")),
            ("redo", key("ctrl+y")),
            ("页面查找", key("ctrl+f")),
            ("find on page?", key("ctrl+f")),
            ("放大页面", key("ctrl+=")),
            ("zoom in!", key("ctrl+=")),
            ("缩小页面", key("ctrl+-")),
            ("zoom out.", key("ctrl+-")),
            ("重置缩放", key("ctrl+0")),
            ("actual size", key("ctrl+0")),
            ("上一页", key("alt+left")),
            ("page back.", key("alt+left")),
            ("下一页", key("alt+right")),
            ("next page", key("alt+right")),
            ("打开记事本", app("记事本")),
            ("open notepad.", app("记事本")),
            ("打开计算器", app("计算器")),
            ("open calculator!", app("计算器")),
            ("打开文件资源管理器", app("文件资源管理器")),
            ("open explorer", app("文件资源管理器")),
            ("打开画图", app("画图")),
            ("open paint.", app("画图")),
            ("打开Edge", app("Microsoft Edge")),
            ("open microsoft edge", app("Microsoft Edge")),
            ("打开谷歌浏览器", app("Google Chrome")),
            ("open chrome", app("Google Chrome")),
        ];
        assert_eq!(cases.len(), 36);
        for (text, action) in cases {
            let plan = parse(text).unwrap_or_else(|| panic!("should match: {text:?}"));
            assert_eq!(plan.action, action, "{text:?}");
            assert!(!plan.rule.is_empty() && !plan.label.is_empty(), "{text:?}");
        }
    }

    #[test]
    fn every_rule_is_reachable_and_has_unique_phrases() {
        let mut seen = std::collections::BTreeSet::new();
        for rule in RULES {
            assert!(!rule.id.is_empty() && !rule.label.is_empty());
            let normalized = rule.phrases.iter().map(|p| normalize(p));
            for words in normalized {
                assert_eq!(parse(&words).as_ref().map(|p| p.rule), Some(rule.id), "{words:?}");
                assert!(seen.insert(words.clone()), "duplicate phrase: {words:?}");
            }
        }
    }

    #[test]
    fn compounds_ambiguities_and_unlisted_requests_stay_with_the_model() {
        let cases = [
            "",
            " \t\n",
            "。",
            "刷新一下",
            "请刷新",
            "刷新。打开计算器",
            "刷新，然后打开计算器",
            "刷新后打开计算器",
            "next tab and reload",
            "reload, then undo",
            "next tab please",
            "打开记事本然后输入你好",
            "打开记事本，输入你好",
            "查找",
            "查找一下",
            "放大那个按钮",
            "后退",
            "下一页里的第一项",
            "确认",
            "确认刷新",
            "不要刷新",
            "停止刷新",
            "结束刷新",
            "取消刷新",
            "打开微信",
            "打开浏览器",
            "open browser",
            "open unknown app",
            "open powershell",
            "打开命令提示符",
        ];
        for text in cases {
            assert_eq!(parse(text), None, "must fall back: {text:?}");
        }
    }

    #[test]
    fn only_sentence_punctuation_is_ignored() {
        for text in ["刷新。", "刷新！", "刷新？", "刷新...", "刷新!?!"] {
            assert_eq!(parse(text).unwrap().rule, "page.reload", "{text:?}");
        }
        for text in ["，刷新", "“刷新”", "刷新，", "刷新。然后撤销"] {
            assert!(parse(text).is_none(), "{text:?}");
        }
    }
}
