//! Writing a component as JSON or NBT.

use crate::{Argument, ClickEvent, Component, Content, HoverEvent, Style, TextFormat};

use super::Data;

// ---------------------------------------------------------------- writing

pub(crate) fn encode<D: Data>(c: &Component, f: TextFormat) -> D {
    if let Some(s) = c.as_plain_str() {
        return D::string(s);
    }
    let mut m: Vec<(String, D)> = Vec::new();
    let mut put = |k: &str, v: D| m.push((k.to_string(), v));
    match &c.content {
        Content::Text(t) => put("text", D::string(t)),
        Content::Translatable {
            key,
            fallback,
            with,
        } => {
            put("translate", D::string(key));
            if let Some(fb) = fallback {
                put("fallback", D::string(fb));
            }
            if !with.is_empty() {
                put(
                    "with",
                    D::list(
                        with.iter()
                            .map(|a| match a {
                                Argument::Component(c) => encode(c, f),
                                Argument::Value(v) => D::from_raw(v),
                            })
                            .collect(),
                    ),
                );
            }
        }
        Content::Keybind(k) => put("keybind", D::string(k)),
        Content::Score { name, objective } => put(
            "score",
            D::map(vec![
                ("name".into(), D::string(name)),
                ("objective".into(), D::string(objective)),
            ]),
        ),
        Content::Selector { pattern, separator } => {
            put("selector", D::string(pattern));
            if let Some(sep) = separator {
                put("separator", encode(sep, f));
            }
        }
        Content::Nbt(n) => {
            put("nbt", D::string(&n.path));
            if let Some(v) = n.interpret {
                put("interpret", D::boolean(v));
            }
            if let Some(v) = n.plain {
                put("plain", D::boolean(v));
            }
            if let Some(sep) = &n.separator {
                put("separator", encode(sep, f));
            }
            for (k, v) in [
                ("source", &n.source),
                ("block", &n.block),
                ("entity", &n.entity),
                ("storage", &n.storage),
            ] {
                if let Some(v) = v {
                    put(k, D::string(v));
                }
            }
        }
        Content::Object(fields) => {
            for (k, v) in fields {
                put(k, D::from_raw(v));
            }
        }
    }
    if !c.extra.is_empty() {
        put(
            "extra",
            D::list(c.extra.iter().map(|e| encode(e, f)).collect()),
        );
    }
    encode_style(&c.style, f, &mut m);
    D::map(m)
}

fn encode_style<D: Data>(s: &Style, f: TextFormat, m: &mut Vec<(String, D)>) {
    let mut put = |k: &str, v: D| m.push((k.to_string(), v));
    if let Some(c) = s.color {
        put("color", D::string(&c.serialize()));
    }
    if let (Some(v), true) = (s.shadow_color, f.shadow_color) {
        put("shadow_color", D::int(v));
    }
    for (k, v) in [
        ("bold", s.bold),
        ("italic", s.italic),
        ("underlined", s.underlined),
        ("strikethrough", s.strikethrough),
        ("obfuscated", s.obfuscated),
    ] {
        if let Some(v) = v {
            put(k, D::boolean(v));
        }
    }
    if let Some(click) = &s.click_event {
        let key = if f.snake_case_events {
            "click_event"
        } else {
            "clickEvent"
        };
        put(key, encode_click(click, f));
    }
    if let Some(hover) = &s.hover_event {
        let key = if f.snake_case_events {
            "hover_event"
        } else {
            "hoverEvent"
        };
        put(key, encode_hover(hover, f));
    }
    if let Some(i) = &s.insertion {
        put("insertion", D::string(i));
    }
    if let Some(font) = &s.font {
        put("font", D::string(font));
    }
}

fn encode_click<D: Data>(c: &ClickEvent, f: TextFormat) -> D {
    let action = |a: &str| ("action".to_string(), D::string(a));
    let field = |k: &str, v: D| (k.to_string(), v);
    let modern = f.snake_case_events;
    // Before 1.21.5 every action had a single string `value`.
    let simple = |a: &str, modern_key: &str, v: &str| {
        let key = if modern { modern_key } else { "value" };
        D::map(vec![action(a), field(key, D::string(v))])
    };
    match c {
        ClickEvent::OpenUrl(u) => simple("open_url", "url", u),
        ClickEvent::OpenFile(p) => simple("open_file", "path", p),
        ClickEvent::RunCommand(cmd) => simple("run_command", "command", cmd),
        ClickEvent::SuggestCommand(cmd) => simple("suggest_command", "command", cmd),
        ClickEvent::CopyToClipboard(v) => simple("copy_to_clipboard", "value", v),
        ClickEvent::ChangePage(p) => {
            if modern {
                D::map(vec![action("change_page"), field("page", D::int(*p))])
            } else {
                D::map(vec![
                    action("change_page"),
                    field("value", D::string(&p.to_string())),
                ])
            }
        }
        ClickEvent::ShowDialog(d) => {
            D::map(vec![action("show_dialog"), field("dialog", D::from_raw(d))])
        }
        ClickEvent::Custom { id, payload } => {
            let mut m = vec![action("custom"), field("id", D::string(id))];
            if let Some(p) = payload {
                m.push(field("payload", D::from_raw(p)));
            }
            D::map(m)
        }
        ClickEvent::Other { action: a, fields } => {
            let mut m = vec![action(a)];
            m.extend(fields.iter().map(|(k, v)| field(k, D::from_raw(v))));
            D::map(m)
        }
    }
}

fn encode_hover<D: Data>(h: &HoverEvent, f: TextFormat) -> D {
    let action = |a: &str| ("action".to_string(), D::string(a));
    let field = |k: &str, v: D| (k.to_string(), v);
    let modern = f.snake_case_events;
    match h {
        HoverEvent::ShowText(text) => {
            let key = if modern { "value" } else { "contents" };
            D::map(vec![action("show_text"), field(key, encode(text, f))])
        }
        HoverEvent::ShowItem {
            id,
            count,
            components,
        } => {
            let mut item = vec![field("id", D::string(id))];
            if let Some(c) = count {
                item.push(field("count", D::int(*c)));
            }
            if let Some(c) = components {
                item.push(field("components", D::from_raw(c)));
            }
            if modern {
                let mut m = vec![action("show_item")];
                m.extend(item);
                D::map(m)
            } else {
                D::map(vec![action("show_item"), field("contents", D::map(item))])
            }
        }
        HoverEvent::ShowEntity {
            entity_type,
            uuid,
            name,
        } => {
            // 1.21.5 renamed `type` to `id` and `id` to `uuid`.
            let (type_key, uuid_key) = if modern {
                ("id", "uuid")
            } else {
                ("type", "id")
            };
            let mut entity = Vec::new();
            if let Some(n) = name {
                entity.push(field("name", encode(n, f)));
            }
            entity.push(field(type_key, D::string(entity_type)));
            entity.push(field(uuid_key, D::uuid(*uuid)));
            if modern {
                let mut m = vec![action("show_entity")];
                m.extend(entity);
                D::map(m)
            } else {
                D::map(vec![
                    action("show_entity"),
                    field("contents", D::map(entity)),
                ])
            }
        }
        HoverEvent::Other { action: a, fields } => {
            let mut m = vec![action(a)];
            m.extend(fields.iter().map(|(k, v)| field(k, D::from_raw(v))));
            D::map(m)
        }
    }
}
