//! Static subset of Ren'Py's image language. Never evaluate Python or ATL.
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub(super) struct Plan {
    pub paths: Vec<String>,
    pub mirror: bool,
    pub size: Option<(i32, i32)>,
    pub offsets: Vec<(i32, i32)>,
}

#[derive(Default)]
struct Choice {
    name: String,
    default: bool,
    path: Option<String>,
    offset: (i32, i32),
}

#[derive(Default)]
struct Group {
    options: Vec<Choice>,
    any: Vec<String>,
    not: Vec<String>,
    optional: bool,
}

#[derive(Default)]
pub(super) struct Definitions {
    layered: HashMap<String, Vec<Group>>,
    named: HashMap<String, Plan>,
    defaults: HashMap<String, String>,
}

fn quoted(s: &str) -> Option<&str> {
    let start = s.find(['"', '\''])?;
    let quote = s.as_bytes()[start] as char;
    let path = s[start + 1..].split_once(quote)?.0;
    (!path.contains(['[', ']', '|']) && !path.is_empty()).then_some(path)
}

fn reference(s: &str) -> String {
    if s.contains('.') {
        s.into()
    } else {
        format!("auto:{s}")
    }
}

fn pair(input: &mut &str) -> Option<(i32, i32)> {
    let (pair, tail) = input.trim_start().strip_prefix('(')?.split_once(')')?;
    let (x, y) = pair.split_once(',')?;
    *input = tail.trim_start().strip_prefix(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

fn composite(source: &str) -> Option<Plan> {
    let mut input = source
        .strip_prefix("LiveComposite(")
        .or_else(|| source.strip_prefix("Composite("))?;
    let size = pair(&mut input)?;
    if size.0 <= 0 || size.1 <= 0 || size.0 > 16384 || size.1 > 16384 {
        return None;
    }
    let mut plan = Plan {
        size: Some(size),
        ..Plan::default()
    };
    loop {
        let pos = pair(&mut input)?;
        input = input.trim_start();
        let q = input.chars().next()?;
        if !matches!(q, '"' | '\'') {
            return None;
        }
        let (path, tail) = input[1..].split_once(q)?;
        if path.contains(['[', ']', '|']) || path.is_empty() {
            return None;
        }
        plan.paths.push(reference(path));
        plan.offsets.push(pos);
        input = tail.trim().trim_start_matches(',').trim();
        if input == ")" {
            return Some(plan);
        }
    }
}

fn condition(header: &str, key: &str) -> Vec<String> {
    let Some((_, tail)) = header.split_once(key) else {
        return vec![];
    };
    tail.trim_start()
        .trim_start_matches('[')
        .split(']')
        .next()
        .unwrap_or_default()
        .split(',')
        .filter_map(quoted)
        .map(str::to_lowercase)
        .collect()
}

fn groups(lines: &[&str]) -> Option<Vec<Group>> {
    let mut result = Vec::<Group>::new();
    let mut group_indent = None;
    for line in lines {
        let s = line.trim();
        let indent = line.len() - line.trim_start().len();
        if s.starts_with("group ") {
            group_indent = Some(indent);
            result.push(Group {
                any: condition(s, "if_any"),
                not: condition(s, "if_not"),
                ..Group::default()
            });
        } else if s.starts_with("attribute ") || s.starts_with("always") {
            let always = s.starts_with("always");
            if always || group_indent.is_none_or(|n| indent <= n) {
                group_indent = None;
                result.push(Group {
                    optional: !always,
                    ..Group::default()
                });
            }
            let name = if always {
                String::new()
            } else {
                s.split_whitespace()
                    .nth(1)?
                    .trim_end_matches(':')
                    .to_lowercase()
            };
            result.last_mut()?.options.push(Choice {
                name,
                default: always
                    || s.split_whitespace()
                        .any(|t| t.trim_end_matches(':') == "default"),
                ..Choice::default()
            });
        } else if s.starts_with("if ") || s.starts_with("elif ") || s.starts_with("else:") {
            return None;
        }
        let Some(choice) = result.last_mut().and_then(|g| g.options.last_mut()) else {
            continue;
        };
        if s.starts_with("group ") {
            continue;
        }
        if let Some(path) = quoted(s) {
            choice.path = Some(reference(path));
        } else if s.contains("Null()") {
            choice.path = Some(String::new());
        }
        let mut tokens = s.split_whitespace();
        while let Some(t) = tokens.next() {
            match t {
                "xpos" | "xoffset" => choice.offset.0 = tokens.next()?.parse().ok()?,
                "ypos" | "yoffset" => choice.offset.1 = tokens.next()?.parse().ok()?,
                _ => (),
            }
        }
    }
    Some(result)
}

impl Definitions {
    pub fn scan(&mut self, source: &str) {
        let lines: Vec<_> = source
            .lines()
            .map(|l| l.split('#').next().unwrap_or("").trim_end())
            .filter(|l| !l.is_empty())
            .collect();
        for (i, line) in lines.iter().enumerate() {
            let s = line.trim_start();
            let indent = line.len() - s.len();
            if let Some(header) = s.strip_prefix("layeredimage ") {
                let tag = header.trim_end_matches(':').trim().to_lowercase();
                let end = lines[i + 1..]
                    .iter()
                    .take_while(|l| l.len() - l.trim_start().len() > indent)
                    .count();
                if let Some(group) = groups(&lines[i + 1..i + 1 + end]) {
                    self.layered.insert(tag, group);
                }
                continue;
            }
            let Some(header) = s.strip_prefix("image ") else {
                continue;
            };
            let (name, rhs, start) = if let Some((name, rhs)) = header.split_once('=') {
                (name, rhs.trim(), i)
            } else if let Some(name) = header.strip_suffix(':') {
                let Some(body) = lines.get(i + 1) else {
                    continue;
                };
                (name, body.trim(), i + 1)
            } else {
                continue;
            };
            let key = name.trim().to_lowercase();
            let mut expr = rhs.to_owned();
            let plan = if rhs.starts_with("LiveComposite(") || rhs.starts_with("Composite(") {
                for more in lines.iter().skip(start + 1).take(256) {
                    if expr.matches('(').count() <= expr.matches(')').count() {
                        break;
                    }
                    expr.push_str(more.trim());
                }
                let Some(plan) = composite(&expr) else {
                    continue;
                };
                plan
            } else if rhs.starts_with(['"', '\''])
                || rhs.starts_with("Transform(")
                || rhs.starts_with("im.Flip(")
            {
                let compact = rhs.replace([' ', '\t'], "");
                if rhs.starts_with("Transform(") && !compact.ends_with(",zoom=1)") {
                    continue;
                }
                if rhs.starts_with("im.Flip(") && !compact.ends_with(",horizontal=True)") {
                    continue;
                }
                let Some(path) = quoted(rhs) else { continue };
                Plan {
                    paths: vec![reference(path)],
                    offsets: vec![(0, 0)],
                    size: None,
                    mirror: rhs.starts_with("im.Flip("),
                }
            } else {
                continue;
            };
            let mut words = key.split_whitespace();
            let Some(mut tag) = words.next() else {
                continue;
            };
            if tag == "side" {
                let Some(next) = words.next() else { continue };
                tag = next;
            }
            let attr = words.next();
            if attr.is_none() || matches!(attr, Some("neutral" | "normal" | "default" | "idle")) {
                self.defaults.insert(tag.into(), key.clone());
            }
            if let Some(attr) = attr {
                for suffix in ["neutral", "normal", "default", "idle"] {
                    if let Some(alias) = attr.strip_suffix(suffix).filter(|s| !s.is_empty()) {
                        self.defaults
                            .entry(alias.into())
                            .or_insert_with(|| key.clone());
                    }
                }
            }
            self.named.insert(key, plan);
        }
    }

    pub fn plan(&self, tag: &str, attrs: &[String]) -> Option<Plan> {
        let tag = tag.to_lowercase();
        if !attrs.is_empty() {
            let key = format!("{} {}", tag, attrs.join(" "));
            if let Some(plan) = self.named.get(&key) {
                return Some(plan.clone());
            }
        }
        let Some(groups) = self.layered.get(&tag) else {
            if !attrs.is_empty() {
                return None;
            }
            return self.named.get(self.defaults.get(&tag)?).cloned();
        };
        if attrs.iter().any(|a| {
            !groups
                .iter()
                .any(|g| g.options.iter().any(|o| o.name == *a))
        }) {
            return None;
        }
        let choices: Vec<_> = groups
            .iter()
            .map(|g| {
                g.options
                    .iter()
                    .find(|o| attrs.contains(&o.name))
                    .or_else(|| g.options.iter().find(|o| o.default))
                    .or_else(|| if g.optional { None } else { g.options.first() })
            })
            .collect();
        let active = |key: &String| choices.iter().flatten().any(|o| o.name == *key);
        let mut plan = Plan::default();
        for (group, choice) in groups.iter().zip(&choices) {
            if group.not.iter().any(active)
                || (!group.any.is_empty() && !group.any.iter().any(active))
            {
                continue;
            }
            let Some(choice) = choice else { continue };
            let path = choice.path.as_ref()?;
            if path.is_empty() {
                continue;
            }
            plan.paths.push(path.clone());
            plan.offsets.push(choice.offset);
        }
        (!plan.paths.is_empty()).then_some(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditional_wardrobe_and_expression_follow_the_selected_attributes() {
        let mut defs = Definitions::default();
        defs.scan(
            r#"
layeredimage friend:
    always:
        "body.png"
    group clothes:
        attribute work "work.png"
        attribute casual default "casual.png"
    group scarf if_not["work"]:
        attribute wool default "scarf.png"
    group tie if_any ["work"]:
        attribute plain default "tie.png"
    group face:
        attribute idle default "idle.png"
        attribute happy:
            "smile.png"
            xpos 40
            ypos 12
    group glasses:
        attribute none default Null()
        attribute specs "glasses.png"
"#,
        );
        assert_eq!(
            defs.plan("friend", &[]).unwrap().paths,
            ["body.png", "casual.png", "scarf.png", "idle.png"]
        );
        let plan = defs
            .plan("friend", &["work".into(), "happy".into()])
            .unwrap();
        assert_eq!(plan.paths, ["body.png", "work.png", "tie.png", "smile.png"]);
        assert_eq!(plan.offsets[3], (40, 12));
        assert!(defs.plan("friend", &["unknown".into()]).is_none());
    }

    #[test]
    fn literal_composites_keep_canvas_origin_and_layer_order() {
        let mut defs = Definitions::default();
        defs.scan(
            r#"
image friend = Composite(
    (900, 720),
    (0, 0), "body.png",
    (-7, 83), "face.webp",
)
image pib normal = im.Flip("pib.png", horizontal=True)
image brindlo raincoat_normal = Transform("raincoat.png", zoom=1)
image friend dynamic = Composite((900,720), (x,0), "eyes.png")
"#,
        );
        let plan = defs.plan("friend", &[]).unwrap();
        assert_eq!(plan.size, Some((900, 720)));
        assert_eq!(plan.offsets, [(0, 0), (-7, 83)]);
        assert!(defs.plan("pib", &["normal".into()]).unwrap().mirror);
        assert!(defs.plan("friend", &["dynamic".into()]).is_none());
        assert_eq!(
            defs.plan("brindlo", &["raincoat_normal".into()])
                .unwrap()
                .paths,
            ["raincoat.png"]
        );
    }
}
