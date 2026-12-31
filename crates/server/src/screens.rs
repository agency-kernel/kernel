//! `/v1/screen-overlays`: the tenant admin's screen customisation (ADR 030): the draft and live documents, a screen's
//! texts per language (the pack's and the tenant's), saving the draft and publishing it. The kernel decides access
//! (the tenant's `Settings`: `view` to read, `edit` and a tenant-wide admin to write), the checks and the version;
//! this edge only shapes the JSON. No key, page or route name appears here: they come from the pack.
use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use kernel::filter_catalogue::Label;
use kernel::ui_overlays::{
    CALLER_TARGETS, HELP_TEXT_PREFIX, NodeOverlay, OverlayDoc, PUBLIC_PAGES, SCREENS_ENTITY,
    ScreenOverlays, ServedFilter, ServedFilters, Surface, Texts, kept_fields, menu, narrow,
    replace_words,
};
use kernel_api::targets::{Dimension, Targets};
use kernel_api::{PortError, Reason};
use manifest::Manifest;
use manifest::i18n::own_text;
use manifest::ui::{Node, ResolvedNode};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

type Res = Result<Json<J>, Problem>;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/screen-overlays", get(read))
        .route("/v1/screen-overlays/draft", put(save))
        .route("/v1/screen-overlays/publish", post(publish))
        .route("/v1/screen-overlays/{route}", get(screen))
        .route("/v1/screens/{entity}", get(page))
        .route("/v1/screens/{entity}/live", get(live))
        .route("/v1/help", get(help))
}

/// `GET /v1/help?locale=&mode=` (ADR 030 decision 12): where the caller gets help. The published link and phone (empty:
/// not set) and the help texts of the caller's own audiences in `locale`, the tenant's live wording applied; `chat`:
/// the agency offers the help chat (f-ai-help-chat, `POST /v1/help/chat`).
async fn help(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let locale = p.get("locale").map(String::as_str);
    let mode = p.get("mode").map(String::as_str);
    let help = s.kernel.help(&c, s.manifest, locale, mode).await?;
    let chat = crate::help_chat::offered(&s, &c).await?;
    Ok(Json(
        json!({ "link": help.link, "phone": help.phone, "texts": help.texts, "chat": chat }),
    ))
}

fn invalid(r: Reason) -> Problem {
    Problem(PortError::Invalid(r))
}

/// The pack's routes as the console lists them: each with its page, the page's entity, its name per language (the
/// entity's label: the console shows no id outside its Details fold), and whether the draft differs from live for it.
fn doc_json(m: &Manifest, o: &ScreenOverlays) -> J {
    let screens: Vec<J> = m
        .ui
        .routes
        .iter()
        .filter_map(|(id, r)| {
            let page = r.variants.iter().find(|v| v.applies_when == Default::default())?;
            let entity = m.ui.pages.get(&page.page).map(|p| p.entity.clone());
            // The screen's name in each language: its entity's label, the words people already read on it.
            let names: BTreeMap<&str, &str> = entity
                .as_deref()
                .and_then(|e| m.blueprint(e))
                .map(|b| m.languages().into_iter().filter_map(|l| Some((l, pack_in(m, l, &b.label)?))).collect())
                .unwrap_or_default();
            let keys = screen_keys(m, &page.page);
            let changed = o.draft.labels.keys().chain(o.live.labels.keys()).any(|l| {
                keys.iter().any(|k| {
                    o.draft.labels.get(l).and_then(|t| t.get(k)) != o.live.labels.get(l).and_then(|t| t.get(k))
                })
            }) || entries(&o.draft.nodes, &page.page) != entries(&o.live.nodes, &page.page);
            Some(json!({ "route": id, "page": page.page, "entity": entity, "names": names, "draft_changed": changed }))
        })
        .collect();
    let [live, draft] = &o.broken_filters;
    json!({
        "version": o.version,
        "draft": o.draft,
        "live": o.live,
        "stale": ([o.live.stale(m), live.stale.clone()].concat()),
        "draft_stale": ([o.draft.stale(m), draft.stale.clone()].concat()),
        // Filters on a record or a field of the agency that is gone or that this reader may not see, not said which.
        "unseen_filters": live.unseen,
        "draft_unseen_filters": draft.unseen,
        // Filters just published that are slow on the agency's own data: a warning, by their place in the document.
        "slow_filters": o.slow,
        "languages": m.languages(),
        // The pack's roles and platforms: the preview's choices (`GET /v1/screen-overlays/{route}?roles=&platform=`).
        "roles": vocabulary(m, Dimension::Audience),
        "platforms": vocabulary(m, Dimension::Platform),
        "screens": screens,
        "terms": terms_json(m),
        "help": help_json(m),
        "public": public_json(m),
        // The menu as the draft orders it (the live one is `live.menu` applied the same way).
        "menu": menu(m.ui.routes.keys(), &o.draft.menu)
            .into_iter()
            .map(|(route, hidden)| json!({ "route": route, "hidden": hidden }))
            .collect::<Vec<_>>(),
    })
}

/// The help texts a tenant rewords (ADR 030 decision 12): each audience with a `help.text.<audience>` label, its name
/// (`target.audience.<audience>`) and the pack's text in each language.
fn help_json(m: &Manifest) -> Vec<J> {
    let langs = m.languages();
    vocabulary(m, Dimension::Audience)
        .into_iter()
        .filter_map(|a| {
            let key = format!("{HELP_TEXT_PREFIX}{a}");
            m.labels.contains_key(&key).then(|| {
                let per = |k: &str| -> BTreeMap<&str, &str> {
                    langs.iter().filter_map(|l| Some((*l, pack_in(m, l, k)?))).collect()
                };
                json!({ "audience": a, "key": key, "names": per(&format!("target.audience.{a}")), "pack": per(&key) })
            })
        })
        .collect()
}

/// The public pages' texts a tenant rewords (ADR 030 decision 13): each page with its parts (`title`, `text`, a
/// `button` where it has one), each part's label key and the pack's text per language.
fn public_json(m: &Manifest) -> Vec<J> {
    let langs = m.languages();
    PUBLIC_PAGES
        .iter()
        .map(|p| {
            let parts: Vec<J> = p
                .parts()
                .into_iter()
                .map(|(part, key)| {
                    let pack: BTreeMap<&str, &str> = langs
                        .iter()
                        .filter_map(|l| Some((*l, pack_in(m, l, &key)?)))
                        .collect();
                    json!({ "part": part, "key": key, "pack": pack })
                })
                .collect();
            json!({ "page": p.id, "parts": parts })
        })
        .collect()
}

/// How many sample texts the glossary page shows per term.
const TERM_SAMPLES: usize = 4;

/// The pack's text of `key` in exactly `lang`.
fn pack_in<'a>(m: &'a Manifest, lang: &str, key: &str) -> Option<&'a str> {
    if lang == manifest::i18n::ENGLISH {
        m.labels.get(key)
    } else {
        m.translations.get(lang).and_then(|t| t.get(key))
    }
    .map(String::as_str)
}

/// The pack's declared terms (decision 10): each with its words per language and a few pack texts that hold it,
/// in every language, where the console shows the glossary's word in place.
fn terms_json(m: &Manifest) -> Vec<J> {
    let langs = m.languages();
    let per_lang = |key: &str| -> BTreeMap<&str, &str> {
        langs
            .iter()
            .filter_map(|l| pack_in(m, l, key).map(|v| (*l, v)))
            .collect()
    };
    m.terms
        .iter()
        .map(|id| {
            let words: BTreeMap<&str, J> = langs
                .iter()
                .filter_map(|l| {
                    let one = pack_in(m, l, &format!("term.{id}.one"))?;
                    let other = pack_in(m, l, &format!("term.{id}.other"))?;
                    Some((*l, json!({ "one": one, "other": other })))
                })
                .collect();
            let mark = |w: &str| (w.to_string(), "\u{1}".to_string());
            let pairs: Vec<(String, String)> = ["one", "other"]
                .iter()
                .filter_map(|f| m.labels.get(&format!("term.{id}.{f}")))
                .flat_map(|w| {
                    let cap: String = w
                        .chars()
                        .take(1)
                        .flat_map(char::to_uppercase)
                        .chain(w.chars().skip(1))
                        .collect();
                    [mark(w), mark(&cap)]
                })
                .collect();
            let samples: Vec<J> = m
                .labels
                .iter()
                .filter(|(k, v)| {
                    !k.starts_with("reason.")
                        && !k.starts_with("term.")
                        && replace_words(v, &pairs) != **v
                })
                .take(TERM_SAMPLES)
                .map(|(k, _)| json!({ "key": k, "pack": per_lang(k) }))
                .collect();
            json!({ "id": id, "words": words, "samples": samples })
        })
        .collect()
}

/// The declared values of one targeting dimension (`targets.yaml`).
fn vocabulary(m: &Manifest, d: Dimension) -> Vec<&str> {
    m.targets
        .values
        .get(&d)
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect()
}

/// The level-2 entries of `page`.
fn entries<'a>(nodes: &'a [NodeOverlay], page: &str) -> Vec<&'a NodeOverlay> {
    nodes.iter().filter(|e| e.page == page).collect()
}

/// The text of `key` in `locale` on the app surface: the tenant's override, else the pack's with the glossary's
/// words, else the key.
fn text(m: &Manifest, over: &Texts, key: &str, locale: Option<&str>) -> String {
    over.text(m, key, locale, Surface::App)
        .unwrap_or_else(|| key.to_string())
}

/// A resolved node with each field's label in `locale`, and `internal` on the fields Cedar masks for readers
/// without `view_internal` (the admin preview: it cannot decide for another principal, so it flags them).
fn node_json(
    m: &Manifest,
    entity: &str,
    n: &ResolvedNode,
    over: &Texts,
    locale: Option<&str>,
    flag: bool,
) -> J {
    let b = m.blueprint(entity);
    let fields: Vec<J> = n
        .fields
        .iter()
        .map(|f| {
            let key = b
                .and_then(|b| b.fields.iter().find(|x| x.name == *f))
                .map_or_else(|| f.clone(), |x| x.label.clone());
            let mut j = json!({ "name": f, "label": text(m, over, &key, locale) });
            if flag
                && b.and_then(|b| b.access.as_ref())
                    .is_some_and(|a| a.internal.contains(f))
            {
                j["internal"] = true.into();
            }
            j
        })
        .collect();
    json!({
        "id": n.id, "block": n.block, "variant": n.variant, "fields": fields,
        "children": n.children.iter().map(|c| node_json(m, entity, c, over, locale, flag)).collect::<Vec<_>>(),
    })
}

/// The pack's node tree of a page, before any target or overlay: each field with its label key and whether a form
/// keeps it (`kept_fields`: a create or a command requires it), each node with the draft's entry for everyone and
/// those for a target (the console's element list).
fn element_json(m: &Manifest, page: &str, entity: &str, n: &Node, draft: &[NodeOverlay]) -> J {
    let b = m.blueprint(entity);
    let required = b.map(kept_fields).unwrap_or_default();
    let fields: Vec<J> = n
        .fields
        .iter()
        .map(|f| {
            let key = b
                .and_then(|b| b.fields.iter().find(|x| x.name == *f))
                .map(|x| x.label.clone());
            let field = b.and_then(|b| b.fields.iter().find(|x| x.name == *f));
            json!({ "name": f, "key": key, "required": n.block == kernel::ui_overlays::FORM_BLOCK && required.contains(f),
                    "internal": b.and_then(|b| b.access.as_ref()).is_some_and(|a| a.internal.contains(f)),
                    "source": field.and_then(|x| source_json(b, x)) })
        })
        .collect();
    let entries = || draft.iter().filter(|e| e.page == page && e.node == n.id);
    json!({
        "id": n.id, "block": n.block, "fields": fields,
        "draft": entries().find(|e| e.applies_when.is_empty()),
        "targeted": entries().filter(|e| !e.applies_when.is_empty()).collect::<Vec<_>>(),
        "children": n.children.iter().map(|c| element_json(m, page, entity, c, draft)).collect::<Vec<_>>(),
    })
}

/// Where a field's choices come from (ADR 035), as the console's Forms tab says it, read-only: a closed list of the
/// pack (`options`), records of an entity (`records`, with the values they must match: an agency's shared list is
/// records of the pack's list values, matched by list code, and the console tells it apart), or an outside lookup
/// (`connector`). Beside it: what is saved (an id, or the text for a lookup), the fields a choice fills, the fields it
/// follows (`$roles` for the caller's roles, never the map: ADR 035 decision 3), whether only live values may be
/// chosen anew and the text field of "Other", with `keys`: the label key of each field it names (the page's texts
/// carry their words, `screen_keys`). None for a field typed freely.
fn source_json(b: Option<&manifest::Blueprint>, f: &manifest::Field) -> Option<J> {
    let s = f.source.as_ref();
    let (kind, of, saves) = match (&f.ref_to, s.and_then(|s| s.connector)) {
        (_, Some(c)) => (
            "connector",
            vec![serde_json::to_value(c).ok()?.as_str()?.to_owned()],
            "text",
        ),
        (Some(e), _) => ("records", vec![e.clone()], "id"),
        (None, None) if !f.rules.options.is_empty() => {
            ("options", f.rules.options.clone(), "value")
        }
        (None, None) => return None,
    };
    let keys: serde_json::Map<String, J> = source_names(f)
        .filter_map(|n| {
            let x = b?.fields.iter().find(|x| x.name == n)?;
            Some((n.to_owned(), J::from(x.label.clone())))
        })
        .collect();
    // The values a record must match: its `ref_where`, which always holds, else those a followed answer picks, one at
    // a time; `$roles` maps none (decision 3). For the agency's shared lists, these are the list codes.
    let matches: BTreeSet<String> = if !f.ref_where.is_empty() {
        f.ref_where.values().cloned().collect()
    } else {
        s.map(|s| s.depends.as_slice())
            .unwrap_or_default()
            .iter()
            .filter(|d| d.on != manifest::ROLES)
            .flat_map(|d| d.map.values().flatten().cloned())
            .collect()
    };
    Some(json!({
        "kind": kind, "of": of, "saves": saves, "keys": keys, "matches": matches,
        "fills": s.map(|s| s.fill.iter().flat_map(|x| x.to()).map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default(),
        "follows": s.map(|s| s.depends.iter().map(|d| d.on.clone()).collect::<Vec<_>>()).unwrap_or_default(),
        "live_only": s.is_some_and(|s| !s.live.is_empty()),
        "other": s.and_then(|s| s.other.clone()),
    }))
}

/// The fields of its own record a field's source names: those a choice follows (not `$roles`), fills, and "Other".
fn source_names(f: &manifest::Field) -> impl Iterator<Item = &str> {
    let s = f.source.as_ref();
    let follows = s
        .into_iter()
        .flat_map(|s| &s.depends)
        .map(|d| d.on.as_str());
    let fills = s.into_iter().flat_map(|s| &s.fill).flat_map(|x| x.to());
    let other = s.and_then(|s| s.other.as_deref());
    follows
        .chain(fills)
        .chain(other)
        .filter(|n| *n != manifest::ROLES)
}

/// Query members naming a target (ADR 011's dimensions a caller may pass); `org_unit` and `period` name records and
/// are not taken here.
fn targets_of(p: &BTreeMap<String, String>, also: &[&str]) -> Result<Targets, Problem> {
    let mut t = Targets::default();
    for (k, v) in p {
        match Dimension::parse(k).filter(|d| CALLER_TARGETS.contains(d)) {
            Some(d) => t.set(d, v),
            None if also.contains(&k.as_str()) => {}
            None => {
                return Err(invalid(
                    Reason::new("field.unknown").with("field", k.as_str()),
                ));
            }
        }
    }
    Ok(t)
}

/// `GET /v1/screens/{entity}?route=…`: the page the caller gets (ADR 030 decision 4: the pack's page for the
/// targets and the caller's roles, the fields Cedar never lets them read removed, the tenant's live overlay applied
/// by `narrow`), with its labels in `?locale=`. A route whose page shows another entity answers not found.
async fn page(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = crate::records::bp(&s, &e)?;
    let t = targets_of(&p, &["route", "locale"])?;
    let route = p
        .get("route")
        .ok_or_else(|| invalid(Reason::new("field.missing").with("field", "route")))?;
    let locale = p.get("locale").map(String::as_str);
    let (page, filters) = s
        .kernel
        .screen_for(&c, s.manifest, route, &t, locale)
        .await?;
    if page.entity != b.entity {
        return Err(Problem(PortError::NotFound));
    }
    let over = s.kernel.screen_labels(&c).await?;
    Ok(Json(json!({
        "route": page.route, "page": page.page, "entity": page.entity,
        "root": node_json(s.manifest, &page.entity, &page.root, &over, locale, false),
        "filters": filters_json(s.manifest, &filters, &over, locale),
    })))
}

/// The filters an agency chose, as a reader gets them (ADR 039), each with its name in the reader's language. A block
/// that is not here shows the pack's.
fn filters_json(m: &Manifest, all: &[ServedFilters], over: &Texts, locale: Option<&str>) -> Vec<J> {
    let word = |x: &ServedFilter| match (own_text(&x.item.labels, locale), &x.label) {
        (Some(t), _) => t.to_string(),
        (None, Label::Text(t)) => t.clone(),
        (None, Label::Key(k)) => over
            .text(m, k, locale, Surface::App)
            .or_else(|| m.label_in(k, locale).map(str::to_string))
            .unwrap_or_else(|| k.clone()),
    };
    // As the document writes it, less who it is for.
    let one = |x: &ServedFilter| {
        let mut j = json!(x.item);
        (j["label"], j["entity"]) = (word(x).into(), json!(x.entity));
        if let Some(o) = j.as_object_mut() {
            o.retain(|k, _| !["labels", "devices", "roles"].contains(&k.as_str()));
        }
        j
    };
    all.iter()
        .map(|f| json!({ "page": f.page, "node": f.node, "items": f.items.iter().map(one).collect::<Vec<_>>() }))
        .collect()
}

/// `GET /v1/screens/{entity}/live?locale=` (ADR 030 decision 11): the live changes an app applies over its own
/// compiled pages of the entity. Node entries as stored (internal fields the caller cannot read taken out by the
/// kernel); the texts of the entity's page keys the tenant changed, in `locale`; the menu by page (each route's
/// default page): its order and hidden pages, only among the routes the caller may open. No menu text. An entry for a
/// target reaches its readers only: the caller's own roles, and the targets the app names as for the page.
async fn live(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(e): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = crate::records::bp(&s, &e)?;
    let m = s.manifest;
    // a caller who may not view the entity gets the answer of an unknown entity: nothing tells the two apart
    let t = targets_of(&p, &["locale"])?;
    let locale = p.get("locale").map(String::as_str);
    let l = match s.kernel.screen_live(&c, m, &e, &t, locale).await {
        Err(PortError::Forbidden | PortError::NotFound) => {
            return Err(invalid(
                Reason::new("entity.unknown").with("entity", e.as_str()),
            ));
        }
        r => r?,
    };
    // the texts of fields the caller can never read are not answered either
    let masked: BTreeSet<String> = b
        .fields
        .iter()
        .filter(|f| l.internal.contains(&f.name))
        .flat_map(|f| {
            let mut keys = vec![f.label.clone()];
            keys.extend(
                f.rules
                    .options
                    .iter()
                    .chain(&f.rules.value_labels)
                    .map(|o| format!("option.{}.{}.{o}", b.entity, f.name)),
            );
            keys
        })
        .collect();
    let pack = Texts::default();
    let changed = |key: &str| {
        let t = l.texts.text(m, key, locale, Surface::App)?;
        (Some(&t) != pack.text(m, key, locale, Surface::App).as_ref()).then_some(t)
    };
    let mut labels = BTreeMap::new();
    for (id, _) in m.ui.pages.iter().filter(|(_, pg)| pg.entity == e) {
        for k in screen_keys(m, id)
            .into_iter()
            .filter(|k| !masked.contains(k))
        {
            if let Some(t) = changed(&k) {
                labels.insert(k, t);
            }
        }
    }
    let page_of = |r: &str| {
        m.ui.routes
            .get(r)
            .and_then(|x| {
                x.variants
                    .iter()
                    .find(|v| v.applies_when == Default::default())
            })
            .map(|v| v.page.clone())
    };
    let order: Vec<String> = l.menu.order.iter().filter_map(|r| page_of(r)).collect();
    let hidden: Vec<String> = l.menu.hidden.iter().filter_map(|r| page_of(r)).collect();
    Ok(Json(json!({
        "version": l.version, "nodes": l.nodes, "labels": labels,
        "filters": filters_json(m, &l.filters, &l.texts, locale),
        "menu": { "order": order, "hidden": hidden },
    })))
}

/// The i18n keys a page shows: its entity, the fields its nodes show with their options, the entity's states and
/// commands. Only keys the pack declares.
fn screen_keys(m: &Manifest, page: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Some(p) = m.ui.pages.get(page) else {
        return out;
    };
    let Some(b) = m.blueprint(&p.entity) else {
        return out;
    };
    let mut nodes = vec![];
    p.root.walk(&mut nodes);
    let shown: BTreeSet<&str> = nodes
        .iter()
        .flat_map(|n| n.fields.iter().map(String::as_str))
        .collect();
    out.insert(b.label.clone());
    for f in b.fields.iter().filter(|f| shown.contains(f.name.as_str())) {
        out.insert(f.label.clone());
        for n in source_names(f) {
            if let Some(x) = b.fields.iter().find(|x| x.name == n) {
                out.insert(x.label.clone());
            }
        }
        for o in f.rules.options.iter().chain(&f.rules.value_labels) {
            out.insert(format!("option.{}.{}.{o}", b.entity, f.name));
        }
    }
    for st in b.lifecycle.iter().flat_map(|l| &l.states) {
        out.insert(st.label.clone());
    }
    for c in b.commands.values() {
        out.insert(c.label.clone());
    }
    out.retain(|k| m.labels.contains_key(k));
    out
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = s.kernel.screen_overlays(&c, s.manifest).await?;
    Ok(Json(doc_json(s.manifest, &o)))
}

/// One screen's texts: for each key the page shows, the pack's text and the draft's and live overrides in every
/// language the pack has.
async fn screen(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(route): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = s.kernel.screen_overlays(&c, s.manifest).await?;
    let targets = targets_of(&p, &["roles", "locale"])?;
    let m = s.manifest;
    let page =
        m.ui.routes
            .get(&route)
            .and_then(|r| {
                r.variants
                    .iter()
                    .find(|v| v.applies_when == Default::default())
            })
            .ok_or_else(|| Problem(PortError::NotFound))?;
    let langs = m.languages();
    let per = |labels: &kernel::ui_overlays::Labels, k: &str| -> BTreeMap<String, String> {
        langs
            .iter()
            .filter_map(|l| {
                labels
                    .get(*l)
                    .and_then(|t| t.get(k))
                    .map(|v| (l.to_string(), v.clone()))
            })
            .collect()
    };
    let texts: Vec<J> = screen_keys(m, &page.page)
        .iter()
        .map(|k| {
            let pack: BTreeMap<&str, &str> = langs
                .iter()
                .filter_map(|l| {
                    let v = if *l == manifest::i18n::ENGLISH {
                        m.labels.get(k)
                    } else {
                        m.translations.get(*l).and_then(|t| t.get(k))
                    };
                    v.map(|v| (*l, v.as_str()))
                })
                .collect();
            json!({ "key": k, "pack": pack, "draft": per(&o.draft.labels, k), "live": per(&o.live.labels, k) })
        })
        .collect();
    // The preview: the pack's page for the chosen role set and targets, with the draft applied (structure only).
    let roles: BTreeSet<String> = p
        .get("roles")
        .map(|r| {
            r.split(',')
                .filter(|x| !x.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    m.targets.check_targets(&targets).map_err(|(d, v)| {
        invalid(
            Reason::new(manifest::targets::UNKNOWN_TARGET)
                .with("dimension", d.as_str())
                .with("value", v),
        )
    })?;
    let mut preview = m
        .screen(&route, &targets, &roles)
        .map_err(|e| Problem(PortError::Internal(e)))?;
    let required = m
        .blueprint(&preview.entity)
        .map(kept_fields)
        .unwrap_or_default();
    let mut chosen = targets.clone();
    chosen.audience = roles;
    narrow(
        &mut preview.root,
        &preview.page,
        &o.draft.nodes,
        &required,
        &chosen,
    );
    let locale = p.get("locale").map(String::as_str);
    let pack_page =
        m.ui.pages
            .get(&page.page)
            .ok_or_else(|| Problem(PortError::NotFound))?;
    Ok(Json(json!({
        "route": route, "page": page.page, "entity": pack_page.entity, "version": o.version, "languages": langs,
        "texts": texts,
        "elements": element_json(m, &page.page, &pack_page.entity, &pack_page.root, &o.draft.nodes),
        "preview": node_json(m, &preview.entity, &preview.root, &o.draft.texts(), locale, true),
    })))
}

fn version_of(m: &serde_json::Map<String, J>) -> Result<i64, Problem> {
    match m.get("version") {
        None | Some(J::Null) => Err(invalid(
            Reason::new("record.version_required").with("entity", SCREENS_ENTITY),
        )),
        Some(v) => v
            .as_i64()
            .ok_or_else(|| invalid(Reason::new("field.wrong_type").with("field", "version"))),
    }
}

/// A body of exactly these members.
fn body_of<'a>(body: &'a J, members: &[&str]) -> Result<&'a serde_json::Map<String, J>, Problem> {
    let o = body
        .as_object()
        .ok_or_else(|| invalid(Reason::new("field.wrong_type").with("field", "body")))?;
    if let Some(k) = o.keys().find(|k| !members.contains(&k.as_str())) {
        return Err(invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        ));
    }
    Ok(o)
}

/// `{ "version": n, "draft": <screen-overlays/1 document> }`.
async fn save(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<J>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = body_of(&body, &["version", "draft"])?;
    let version = version_of(o)?;
    let draft = match o.get("draft") {
        Some(d) => d.clone(),
        None => serde_json::to_value(OverlayDoc::default()).unwrap_or(J::Null),
    };
    let o = s
        .kernel
        .save_screen_draft(&c, s.manifest, version, &draft)
        .await?;
    Ok(Json(doc_json(s.manifest, &o)))
}

/// `{ "version": n, "reason": "..." }`.
async fn publish(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<J>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let o = body_of(&body, &["version", "reason"])?;
    let version = version_of(o)?;
    let reason = match o.get("reason") {
        Some(J::String(r)) => r.as_str(),
        None | Some(J::Null) => "",
        Some(_) => {
            return Err(invalid(
                Reason::new("field.wrong_type").with("field", "reason"),
            ));
        }
    };
    let o = s
        .kernel
        .publish_screens(&c, s.manifest, version, reason)
        .await?;
    Ok(Json(doc_json(s.manifest, &o)))
}

#[cfg(test)]
mod source_tests {
    use super::source_json;
    use serde_json::json;

    fn field(yaml: &str) -> manifest::Field {
        serde_yaml_ng::from_str(yaml).unwrap()
    }

    #[test]
    fn each_kind_of_source_says_what_it_saves_fills_and_follows() {
        let typed = field("{ name: note, type: text, label: x }");
        assert_eq!(
            source_json(None, &typed),
            None,
            "sources: a typed field has no source"
        );
        let options = field("{ name: mode, type: text, label: x, rules: { options: [a, b] } }");
        assert_eq!(source_json(None, &options).unwrap()["kind"], "options");
        assert_eq!(
            source_json(None, &options).unwrap()["of"],
            json!(["a", "b"])
        );
        let records = field(
            "{ name: school_id, type: uuid, nullable: true, label: x, ref: establishment, source: { live: [active], \
             depends: [{ on: city_id, match: city_id }, { on: $roles, match: kind, map: { tutor: [school] } }], \
             fill: [{ to: school_town, pick: town }], other: school_other } }",
        );
        assert_eq!(
            source_json(None, &records).unwrap()["matches"],
            json!([]),
            "sources: no value of the roles map is matched"
        );
        assert_eq!(
            source_json(None, &records).unwrap(),
            json!({ "kind": "records", "of": ["establishment"], "saves": "id", "fills": ["school_town"],
                    "follows": ["city_id", "$roles"], "live_only": true, "other": "school_other", "keys": {}, "matches": [] }),
            "sources: a records source with what it fills and follows, never the roles map"
        );
        let list = field(
            "{ name: reason_id, type: uuid, nullable: true, label: x, ref: option_value, ref_where: { list_code: pair_end }, \
             source: { depends: [{ on: mode, match: list_code, map: { remote: [cancel_remote] } }] } }",
        );
        let l = source_json(None, &list).unwrap();
        assert_eq!(
            (&l["kind"], &l["of"], &l["matches"]),
            (
                &json!("records"),
                &json!(["option_value"]),
                &json!(["pair_end"])
            ),
            "sources: a list's ref_where code always holds, so it is the list"
        );
        let followed = field(
            "{ name: reason_id, type: uuid, nullable: true, label: x, ref: option_value, source: { depends: [\
             { on: mode, match: list_code, map: { remote: [cancel_remote], in_person: [cancel_room] } }, \
             { on: $roles, match: list_code, map: { tutor: [secret_tutor_list] } }] } }",
        );
        assert_eq!(
            source_json(None, &followed).unwrap()["matches"],
            json!(["cancel_remote", "cancel_room"]),
            "sources: a list followed by an answer names the codes it picks, never those of the roles map"
        );
        let packs = manifest::load_packs(None).unwrap();
        let m = &packs
            .iter()
            .find(|p| p.manifest.pack == "tutoring")
            .unwrap()
            .manifest;
        let b = m.blueprint("occurrence").unwrap();
        let reason = b
            .fields
            .iter()
            .find(|f| f.name == "absence_reason_id")
            .unwrap();
        assert_eq!(
            source_json(Some(b), reason).unwrap()["keys"],
            json!({ "absent_party": "field.occurrence.absent_party" }),
            "sources: each field a source names comes with its label key"
        );
        let address = field(
            "{ name: street, type: text, nullable: true, label: x, source: { connector: address } }",
        );
        let a = source_json(None, &address).unwrap();
        assert_eq!(
            (&a["kind"], &a["of"], &a["saves"]),
            (&json!("connector"), &json!(["address"]), &json!("text"))
        );
    }
}
