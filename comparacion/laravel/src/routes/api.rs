use laravel::prelude::*;

use crate::http::handlers::{cuentas, pedidos, productos, salud};

pub fn routes(route: &mut Router) {
    route.get("/salud", salud::salud);
    route.get("/espera", salud::espera);
    route.get("/productos", productos::lista);
    route.get("/productos/{id}", productos::uno);
    route.get("/orm/productos", productos::lista_orm);
    route.get("/orm/productos/{id}", productos::uno_orm);
    route.post("/pedidos", pedidos::crear);
    route.post("/entrar", cuentas::entrar);
}
