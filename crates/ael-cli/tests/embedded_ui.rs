#![cfg(ael_embedded_ui)]

#[path = "support/http.rs"]
mod http;

use ael_testkit::TestRepo;

use http::{http_raw_request, spawn_http_server};

#[test]
fn serve_uses_embedded_workbench_outside_the_checkout() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("workbench", &[]).write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("fixture") { title = "Fixture", statement = "Serve the Workbench." }
        "#,
    );
    assert!(!repo.root().join("ui/dist").exists());
    let (_guard, addr) = spawn_http_server(repo.root(), &[]);

    let (status, head, index) = http_raw_request(&addr, "GET", "/");
    assert_eq!(status, 200);
    assert!(head.contains("text/html"), "{head}");
    let (status, head, deep_link) = http_raw_request(&addr, "GET", "/w/self");
    assert_eq!(status, 200);
    assert!(head.contains("text/html"), "{head}");
    assert_eq!(index, deep_link);

    for (extension, mime) in [(".js", "application/javascript"), (".css", "text/css")] {
        let asset = index
            .split('"')
            .find(|part| part.starts_with("/assets/") && part.ends_with(extension))
            .unwrap();
        let (status, head, body) = http_raw_request(&addr, "GET", asset);
        assert_eq!(status, 200, "{asset}");
        assert!(head.contains(mime), "{head}");
        assert!(
            head.contains("cache-control: public, max-age=31536000, immutable"),
            "{head}"
        );
        assert!(!body.is_empty());
    }
}
