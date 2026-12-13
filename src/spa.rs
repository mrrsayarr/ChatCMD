use std::path::PathBuf;

use axum::{Router, routing::get_service};
use tower_http::services::{ServeDir, ServeFile};

pub(crate) fn with_frontend<S>(router: Router<S>, frontend_dir: PathBuf) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let index = frontend_dir.join("index.html");
    router
        .route_service("/diagnostics", get_service(ServeFile::new(index.clone())))
        .route_service("/diagnostics/", get_service(ServeFile::new(index.clone())))
        .fallback_service(ServeDir::new(frontend_dir).not_found_service(ServeFile::new(index)))
}

#[cfg(test)]
mod tests {
    use axum::{Router, body::Body, http::Request};
    use tower::ServiceExt;

    use super::with_frontend;

    #[tokio::test]
    async fn diagnostics_entry_routes_and_other_spa_routes_serve_the_index() {
        let directory = tempfile::tempdir().expect("frontend directory");
        std::fs::write(directory.path().join("index.html"), "spa shell")
            .expect("write frontend index");
        std::fs::write(directory.path().join("app.js"), "static asset")
            .expect("write frontend asset");
        let app = with_frontend(Router::new(), directory.path().to_path_buf());

        for path in ["/diagnostics", "/diagnostics/"] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), axum::http::StatusCode::OK, "{path}");
        }
        for path in ["/tasks/123", "/api/unknown", "/mcp/unknown", "/missing.js"] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                axum::http::StatusCode::NOT_FOUND,
                "{path}"
            );
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            assert_eq!(body, "spa shell", "{path} fallback body");
        }
    }
}
