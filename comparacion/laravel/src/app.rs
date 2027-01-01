use laravel::Application;
use laravel::foundation::ApplicationBuilder;

use crate::routes;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .with_routing(|routing, _| {
            routing
                .api(routes::api::routes)
                // The page needs no session, so it runs outside the `web` group, as in the other two.
                .routes(routes::paginas::routes)
                .health("/up");
        })
}
