//! Validação e dimensionamento de miniaturas, fora da thread gráfica (RFC §03).

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ThumbError {
    #[error("assinatura PNG ausente")]
    NotPng,
    #[error("dados PNG truncados")]
    Truncated,
    #[error("dimensão zero no PNG")]
    ZeroDimension,
    #[error("imagem acima do limite de {max_pixels} pixels ({width} × {height})")]
    TooManyPixels {
        width: u32,
        height: u32,
        max_pixels: u32,
    },
}

/// Verifica a assinatura e o chunk IHDR e aplica o limite de pixels antes de
/// qualquer decodificação completa.
pub fn decode_thumbnail(bytes: &[u8], max_pixels: u32) -> Result<Vec<u8>, ThumbError> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 8 || bytes[..8] != *SIGNATURE {
        return Err(ThumbError::NotPng);
    }
    if bytes.len() < 24 || bytes[8..12] != 13u32.to_be_bytes() || &bytes[12..16] != b"IHDR" {
        return Err(ThumbError::Truncated);
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    if width == 0 || height == 0 {
        return Err(ThumbError::ZeroDimension);
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > u64::from(max_pixels) {
        return Err(ThumbError::TooManyPixels {
            width,
            height,
            max_pixels,
        });
    }
    Ok(bytes.to_vec())
}

/// Dimensões da miniatura: nunca amplia, mantém a proporção e cabe na caixa.
pub fn thumbnail_scale(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let ratio = (f64::from(width) / f64::from(height)).max(f64::MIN);
    let mut w = width.min(max_width);
    let mut h = ((f64::from(w) / ratio).round() as u32).min(max_height);
    if f64::from(h) * ratio > f64::from(max_width) {
        h = ((f64::from(max_width) / ratio).round() as u32).max(1);
        w = max_width.min(width);
    }
    (w.max(1), h.max(1))
}
