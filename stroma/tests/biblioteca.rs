//! Finding texts by their meaning, on every database.

use stroma::ai::{Embedder, Library, library};
use stroma::db::migrate;
use stroma::sql;
use stroma::testing::databases;

#[tokio::test]
async fn encuentra_lo_parecido_y_solo_en_su_estante() {
    for db in databases("biblioteca").await {
        migrate(&db, &[library::migrations()]).await.unwrap();
        let m = Embedder::fake();
        let (ana, luis) = (Library::new(&db, "ana", &m), Library::new(&db, "luis", &m));
        let textos = [("envios", "Los envíos tardan tres días"), ("pan", "El pan cuesta 40 pesos"), ("horario", "Abrimos a las ocho")];
        assert_eq!(ana.put(&textos).await.unwrap(), 3);
        assert_eq!(luis.put(&[("secreto", "El pan de Luis cuesta 10 pesos")]).await.unwrap(), 1);

        let r = ana.search("¿Cuánto cuesta el pan?", 2).await.unwrap();
        assert_eq!((r.len(), r[0].id.as_str(), r[0].text.as_str()), (2, "pan", "El pan cuesta 40 pesos"));
        assert!(r[0].closeness > r[1].closeness && r[0].closeness <= 1.001);

        // Only what changed is measured again.
        assert_eq!(ana.put(&textos).await.unwrap(), 0);
        assert_eq!(ana.put(&[("pan", "El bolillo cuesta 3 pesos"), ("envios", textos[0].1)]).await.unwrap(), 1);
        assert_eq!(ana.search("bolillo", 1).await.unwrap()[0].text, "El bolillo cuesta 3 pesos");

        // Another model does not mix with this one.
        let otra = Library::new(&db, "ana", &m.clone().size(64));
        assert!(otra.search("bolillo", 5).await.unwrap().is_empty());
        assert_eq!(otra.put(&textos).await.unwrap(), 3);
        assert!(ana.search("bolillo", 5).await.unwrap().is_empty());

        assert_eq!(otra.forget(&["pan", "nada"]).await.unwrap(), 1);
        assert_eq!(otra.search("pan", 9).await.unwrap().len(), 2);
        assert_eq!(sql!("SELECT count(*) FROM stroma_library").scalar::<i64>(&db).await.unwrap(), 3);
    }
}

#[tokio::test]
async fn busca_en_mas_de_una_pagina() {
    let db = stroma::Db::memory().await;
    migrate(&db, &[library::migrations()]).await.unwrap();
    let l = Library::new(&db, "todo", &Embedder::fake().size(4096));
    let muchos: Vec<(String, String)> = (0..2100).map(|i| (format!("{i:04}"), format!("texto numero{i}"))).collect();
    assert_eq!(l.put(&muchos).await.unwrap(), 2100);
    assert_eq!(l.search("numero2050", 1).await.unwrap()[0].id, "2050");
    assert_eq!(l.search("numero3", 3).await.unwrap()[0].id, "0003");
}
