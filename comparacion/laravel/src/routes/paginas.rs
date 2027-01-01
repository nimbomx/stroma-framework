use laravel::prelude::*;

use crate::http::handlers::productos;

pub fn routes(route: &mut Router) {
    route.get("/tienda", productos::pagina);
}
