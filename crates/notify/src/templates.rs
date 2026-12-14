//! Message templates: `{{variable}}` markers, one body per language (`en`, `ur`), a version that
//! goes up on every save.

use std::collections::BTreeMap;

use floor::api::{Channel, PutTemplate, Template, TemplateContent, TemplateVariable};
use floor_core::{Error, Result, projects};
use serde_json::{Map, Value};
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::NotifyState;

pub const LANGS: [&str; 2] = ["en", "ur"];

/// A template filled in for one language.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    pub lang: String,
    pub subject: Option<String>,
    pub text: String,
    pub html: Option<String>,
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Every `{{ name }}` in `body`, in order.
pub fn markers(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else { break };
        let name = after[..end].trim();
        if !name.is_empty() && !out.iter().any(|n| n == name) {
            out.push(name.to_owned());
        }
        rest = &after[end + 2..];
    }
    out
}

/// Replace `{{ name }}` markers with values (HTML-escaped when `html`); unknown names become
/// empty.
pub fn fill(body: &str, vars: &Map<String, Value>, html: bool) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let value = vars
            .get(after[..end].trim())
            .map(value_text)
            .unwrap_or_default();
        out.push_str(&if html { escape_html(&value) } else { value });
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// Pick the language and fill in the variables, checking the required ones are there.
pub fn render(
    content: &BTreeMap<String, TemplateContent>,
    variables: &[TemplateVariable],
    lang: Option<&str>,
    vars: &Map<String, Value>,
) -> Result<Rendered> {
    let lang = match lang {
        Some(l) => l.to_owned(),
        None if content.contains_key("en") => "en".to_owned(),
        None => content
            .keys()
            .next()
            .cloned()
            .unwrap_or_else(|| "en".to_owned()),
    };
    let Some(c) = content.get(&lang) else {
        return Err(Error::invalid(format!(
            "this template has no {lang:?} version; it has {}",
            content.keys().cloned().collect::<Vec<_>>().join(", ")
        )));
    };
    let missing: Vec<&str> = variables
        .iter()
        .filter(|v| {
            v.required
                && vars
                    .get(&v.name)
                    .is_none_or(|x| value_text(x).trim().is_empty())
        })
        .map(|v| v.name.as_str())
        .collect();
    if !missing.is_empty() {
        return Err(Error::invalid(format!(
            "missing variables: {}",
            missing.join(", ")
        )));
    }
    Ok(Rendered {
        subject: c.subject.as_deref().map(|s| fill(s, vars, false)),
        text: fill(&c.text, vars, false),
        html: c.html.as_deref().map(|h| fill(h, vars, true)),
        lang,
    })
}

/// Sample values for a test send.
pub fn samples(variables: &[TemplateVariable]) -> Map<String, Value> {
    variables
        .iter()
        .map(|v| (v.name.clone(), Value::String(v.sample.clone())))
        .collect()
}

fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(
            "template names are lowercase letters, digits and _, like sl_fault_alert",
        ))
    }
}

fn check(input: &PutTemplate) -> Result<()> {
    if input.content.is_empty() {
        return Err(Error::invalid("add an English or Urdu version"));
    }
    for (lang, c) in &input.content {
        if !LANGS.contains(&lang.as_str()) {
            return Err(Error::invalid(format!(
                "language {lang:?} must be en or ur"
            )));
        }
        if c.text.trim().is_empty() {
            return Err(Error::invalid(format!("the {lang} text is empty")));
        }
        if input.channel == Channel::Email
            && c.subject.as_deref().is_none_or(|s| s.trim().is_empty())
        {
            return Err(Error::invalid(format!(
                "the {lang} version needs a subject"
            )));
        }
        if c.text.len() > 64 * 1024 || c.html.as_ref().is_some_and(|h| h.len() > 256 * 1024) {
            return Err(Error::invalid(
                "a template body is at most 64 KB of text and 256 KB of HTML",
            ));
        }
    }
    let mut seen = Vec::new();
    for v in &input.variables {
        if v.name.is_empty()
            || !v
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(Error::invalid(format!(
                "variable {:?} must be letters, digits and _",
                v.name
            )));
        }
        if seen.contains(&&v.name) {
            return Err(Error::invalid(format!(
                "variable {} is listed twice",
                v.name
            )));
        }
        seen.push(&v.name);
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    project: String,
    name: String,
    channel: String,
    description: String,
    content: Json<BTreeMap<String, TemplateContent>>,
    variables: Json<Vec<TemplateVariable>>,
    version: i32,
    updated_at: OffsetDateTime,
    updated_by: String,
    sent_today: i64,
}

pub fn channel(s: &str) -> Channel {
    match s {
        "push" => Channel::Push,
        "sms" => Channel::Sms,
        "whatsapp" => Channel::Whatsapp,
        _ => Channel::Email,
    }
}

pub fn channel_str(c: Channel) -> &'static str {
    match c {
        Channel::Email => "email",
        Channel::Sms => "sms",
        Channel::Push => "push",
        Channel::Whatsapp => "whatsapp",
    }
}

impl From<Row> for Template {
    fn from(r: Row) -> Self {
        Self {
            id: r.id,
            project: r.project,
            name: r.name,
            channel: channel(&r.channel),
            description: r.description,
            content: r.content.0,
            variables: r.variables.0,
            version: r.version,
            updated_at: r.updated_at,
            updated_by: r.updated_by,
            sent_today: r.sent_today,
        }
    }
}

macro_rules! select_templates {
    ($tail:literal) => {
        concat!(
            "SELECT t.id, p.slug AS project, t.name, t.channel, t.description, t.content,
                    t.variables, t.version, t.updated_at, t.updated_by,
                    (SELECT count(*) FROM notify.messages m
                      WHERE m.project_id = t.project_id AND m.template = t.name
                        AND m.created_at >= date_trunc('day', now() AT TIME ZONE 'Asia/Karachi')
                                            AT TIME ZONE 'Asia/Karachi') AS sent_today
             FROM notify.templates t JOIN core.projects p ON p.id = t.project_id ",
            $tail
        )
    };
}

pub async fn list(s: &NotifyState, slug: Option<&str>) -> Result<Vec<Template>> {
    if let Some(slug) = slug {
        projects::id_for_slug(&s.db, slug).await?;
    }
    let rows: Vec<Row> = sqlx::query_as(select_templates!(
        "WHERE ($1::text IS NULL OR p.slug = $1) ORDER BY p.slug, t.name"
    ))
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get(s: &NotifyState, slug: &str, name: &str) -> Result<Template> {
    let row: Option<Row> = sqlx::query_as(select_templates!("WHERE p.slug = $1 AND t.name = $2"))
        .bind(slug)
        .bind(name)
        .fetch_optional(&s.db)
        .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found(format!("no template {name:?} in {slug}")))
}

/// Create the template, or save the next version of it.
pub async fn put(
    s: &NotifyState,
    slug: &str,
    name: &str,
    input: PutTemplate,
    actor: &str,
) -> Result<Template> {
    check_name(name)?;
    check(&input)?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let existing: Option<String> = sqlx::query_scalar(
        "SELECT channel FROM notify.templates WHERE project_id = $1 AND name = $2",
    )
    .bind(project_id)
    .bind(name)
    .fetch_optional(&s.db)
    .await?;
    if let Some(c) = existing
        && channel(&c) != input.channel
    {
        return Err(Error::conflict(format!(
            "{name} is a {c} template; its channel can't change"
        )));
    }
    sqlx::query(
        "INSERT INTO notify.templates
            (id, project_id, name, channel, description, content, variables, updated_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (project_id, name) DO UPDATE SET
            description = EXCLUDED.description, content = EXCLUDED.content,
            variables = EXCLUDED.variables, version = notify.templates.version + 1,
            updated_at = now(), updated_by = EXCLUDED.updated_by",
    )
    .bind(Uuid::now_v7())
    .bind(project_id)
    .bind(name)
    .bind(channel_str(input.channel))
    .bind(input.description.trim())
    .bind(Json(&input.content))
    .bind(Json(&input.variables))
    .bind(actor)
    .execute(&s.db)
    .await?;
    get(s, slug, name).await
}

pub async fn delete(s: &NotifyState, slug: &str, name: &str) -> Result<()> {
    let done = sqlx::query(
        "DELETE FROM notify.templates t USING core.projects p
         WHERE p.id = t.project_id AND p.slug = $1 AND t.name = $2",
    )
    .bind(slug)
    .bind(name)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("no template {name:?} in {slug}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fills_markers() {
        let vars = json!({ "guest_name": "Ahmed <Raza>", "gate": 2 })
            .as_object()
            .unwrap()
            .clone();
        assert_eq!(
            fill("Hi {{guest_name}}, gate {{ gate }}.", &vars, false),
            "Hi Ahmed <Raza>, gate 2."
        );
        assert_eq!(
            fill("<b>{{guest_name}}</b>", &vars, true),
            "<b>Ahmed &lt;Raza&gt;</b>"
        );
        assert_eq!(fill("{{missing}}!", &vars, false), "!");
        assert_eq!(fill("unclosed {{ x", &vars, false), "unclosed {{ x");
        assert_eq!(markers("{{a}} {{ b }} {{a}}"), vec!["a", "b"]);
    }

    #[test]
    fn renders_languages_and_checks_required() {
        let mut content = BTreeMap::new();
        content.insert(
            "ur".into(),
            TemplateContent {
                subject: None,
                text: "{{name}} کا پاس".into(),
                html: None,
            },
        );
        let vars = vec![TemplateVariable {
            name: "name".into(),
            required: true,
            sample: "Ahmed".into(),
        }];
        let r = render(&content, &vars, None, &samples(&vars)).unwrap();
        assert_eq!(r.lang, "ur", "the only language when English is missing");
        assert_eq!(r.text, "Ahmed کا پاس");
        assert!(render(&content, &vars, Some("en"), &samples(&vars)).is_err());
        assert!(
            render(&content, &vars, None, &Map::new()).is_err(),
            "required variable"
        );
    }
}
