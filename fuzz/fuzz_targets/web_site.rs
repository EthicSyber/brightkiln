#![no_main]
//! Sites: pages of any HTML and Markdown, with addresses, sources and files from the input (parts are split at a byte 1). Making and
//! checking one never panics. If it has no problems, every link of every page, read as a browser reads it, leads to a page or file.
use brightkiln::data::Document;
use brightkiln::web::html::Child;
use brightkiln::web::markdown::Markdown;
use brightkiln::web::site::{Site, SitePage};
use brightkiln::web::url::{percent_decode, Url};
use libfuzzer_sys::fuzz_target;

const HOME: &str = "https://a.example/s%20t/";

fuzz_target!(|data: &[u8]| {
    let [how, rest @ ..] = data else { return };
    let text = String::from_utf8_lossy(rest);
    let parts: Vec<&str> = text.split('\u{1}').take(24).collect();
    let mut site = Site::new(HOME, "S").unwrap();
    let mut there = vec!["search.json".to_string(), "sitemap.xml".to_string()];
    let mut pages = Vec::new();
    for (i, p) in parts.chunks(3).enumerate() {
        let [address, source, body] = p else { break };
        if source.starts_with('!') {
            if site.add_file(address, body).is_ok() {
                there.push(address.to_string());
            }
            continue;
        }
        let page = SitePage::new(address, "T").in_menu(i != 3).starts_part(i == 2).source(source);
        let page = match how & 1 {
            0 => page.child(Child::trusted_html(*body)),
            _ => match Markdown::new().to_document(body) {
                Ok(d) => page.child(d),
                Err(_) => continue,
            },
        };
        let page = if how & 2 != 0 && i == 1 { page.under(Some(parts[0])) } else { page };
        if site.add(page).is_ok() {
            there.push(match address.is_empty() || address.ends_with('/') {
                true => format!("{address}index.html"),
                false => address.to_string(),
            });
            pages.push(address.to_string());
        }
    }
    if how & 4 != 0 {
        site.elsewhere(|file, _| file.contains('x').then(|| "https://b.example/".to_string()));
    }
    let Ok(report) = site.check() else { return };
    if !report.problems.is_empty() {
        report.problems.iter().for_each(|p| drop(p.to_string()));
        return;
    }
    let base = Url::parse(HOME).unwrap();
    for address in pages {
        let html = site.page_html(&address).unwrap();
        let doc = Document::parse_html(&html).unwrap();
        let mut here = base.clone();
        here.set_path(&format!("/s t/{}", address.replace('%', "%25").replace('#', "%23"))).unwrap();
        for a in doc.query_all("a[href], img[src]").unwrap() {
            let link = a.attr("href").filter(|_| a.name() == Some("a")).or(a.attr("src")).unwrap_or("");
            let to = here.join(link).unwrap();
            assert_ne!(to.scheme(), "site", "{html}");
            if to.origin() != base.origin() {
                continue;
            }
            let path = String::from_utf8(percent_decode(to.path())).unwrap();
            let mut file = path.strip_prefix("/s t/").expect("in the site").to_string();
            if file.is_empty() || file.ends_with('/') {
                file.push_str("index.html");
            }
            assert!(there.contains(&file), "{link:?} on /{address}");
        }
    }
});
