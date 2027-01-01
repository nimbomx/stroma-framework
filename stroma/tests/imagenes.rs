//! Los tamaños de una imagen.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use stroma::images::{Images, Unreadable, Version};

/// Una foto con textura: rojo arriba y azul abajo.
fn foto(w: u32, h: u32) -> Vec<u8> {
    let i = RgbImage::from_fn(w, h, |x, y| {
        let n = ((x * 7919 + y * 104_729) % 61) as u8;
        if y < h / 2 { Rgb([190 + n, n, n]) } else { Rgb([n, n, 190 + n]) }
    });
    guardar(i.into(), ImageFormat::Jpeg)
}
fn guardar(i: DynamicImage, f: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(vec![]);
    i.write_to(&mut out, f).unwrap();
    out.into_inner()
}
fn abrir(v: &Version) -> DynamicImage {
    let i = image::load_from_memory_with_format(&v.bytes, ImageFormat::WebP).unwrap();
    assert_eq!((i.width(), i.height()), (v.width, v.height));
    i
}

#[tokio::test]
async fn una_foto_sale_en_varios_tamanos_y_nunca_mas_grande() {
    let original = foto(1000, 500);
    let p = Images::new().make(original.clone()).await.unwrap();
    assert_eq!((p.width, p.height), (1000, 500));
    assert_eq!(p.versions.iter().map(|v| (v.width, v.height)).collect::<Vec<_>>(), [(320, 160), (640, 320), (960, 480), (1000, 500)]);
    for v in &p.versions {
        assert!(v.bytes.len() < original.len());
        let i = abrir(v).to_rgb8();
        let (arriba, abajo) = (i.get_pixel(v.width / 2, v.height / 4), i.get_pixel(v.width / 2, v.height * 3 / 4));
        assert!(arriba[0] > 150 && arriba[2] < 90 && abajo[2] > 150 && abajo[0] < 90, "{arriba:?} {abajo:?}");
    }
    let otra = Images::new().widths(&[500, 0, 200, 200]).make(original).await.unwrap();
    assert_eq!(otra.versions.iter().map(|v| v.width).collect::<Vec<_>>(), [200, 500]);
}

#[test]
fn una_foto_de_lado_sale_derecha_y_conserva_su_color() {
    let original = foto(400, 200);
    // Girada 90 grados, y con un perfil de color...
    let exif = b"\xff\xe1\x00\x22Exif\0\0MM\x00\x2a\x00\x00\x00\x08\x00\x01\x01\x12\x00\x03\x00\x00\x00\x01\x00\x06\0\0\0\0\0\0";
    let mut perfil = vec![7u8; 201];
    perfil[16..20].copy_from_slice(b"RGB ");
    let icc = [b"\xff\xe2".as_slice(), &(201u16 + 16).to_be_bytes(), b"ICC_PROFILE\0\x01\x01", &perfil].concat();
    let de_lado = [&original[..2], exif, &icc, &original[2..]].concat();
    let p = Images::new().make_now(&de_lado).unwrap();
    assert_eq!((p.width, p.height), (200, 400));
    let v = p.versions.last().unwrap();
    let i = abrir(v).to_rgb8();
    // Lo de arriba queda a la derecha...
    assert!(i.get_pixel(150, 200)[0] > 150 && i.get_pixel(50, 200)[2] > 150);
    let mut d = image::codecs::webp::WebPDecoder::new(Cursor::new(&v.bytes)).unwrap();
    assert_eq!(d.icc_profile().unwrap(), Some(perfil));
}

#[test]
fn lo_transparente_sigue_transparente() {
    let i = RgbaImage::from_fn(700, 700, |x, y| if x < 350 { Rgba([0, 0, 0, 0]) } else { Rgba([(x % 251) as u8, (y % 241) as u8, (x * y % 239) as u8, 255]) });
    let p = Images::new().make_now(&guardar(i.into(), ImageFormat::Png)).unwrap();
    let v = &p.versions[0];
    let i = abrir(v).to_rgba8();
    assert_eq!((v.width, i.get_pixel(50, 100)[3], i.get_pixel(300, 100)[3]), (320, 0, 255));
}

#[test]
fn lo_que_no_se_puede_abrir_se_dice() {
    let i = Images::new();
    assert_eq!(i.make_now(b"<svg/>"), Err(Unreadable::Format));
    let foto = foto(400, 200);
    for n in [0, 3, 20, 200] {
        assert!(i.make_now(&foto[..n]).is_err(), "{n}");
    }
    // Un PNG que dice medir 60,000 por 60,000 no pide memoria...
    let mut bomba = guardar(RgbImage::new(4, 4).into(), ImageFormat::Png);
    bomba[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
    assert!(matches!(i.make_now(&bomba), Err(Unreadable::TooBig | Unreadable::Damaged)));
    // Una animación se queda como está...
    let gif = i.make_now(b"GIF89a\x40\x01\xf0\x00\0\0\0").unwrap();
    assert_eq!((gif.width, gif.height, gif.versions.len()), (320, 240, 0));
}
