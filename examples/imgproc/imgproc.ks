// Stage 4.2 Image Processing Library (Pure KS-Lang)
//
// Exercises Stage 3 performance edges on real 2D image-processing workloads:
//   - `@soa` `Pixel` for automatic planar RGB `f32` storage
//   - `@fast_math` for FMA / vectorization on tone curves & color matrices
//   - `vector for` for explicit SIMD 2D separable Gaussian blur and Sobel edge detection
//   - Binary PPM (`P6`) encoder/decoder using `Bytes` (zero external C libraries)

@soa
pub type Pixel {
    r: f32,
    g: f32,
    b: f32,
}

pub type Image {
    width: usize,
    height: usize,
    pixels: List[Pixel],
}

pub type ImgError {
    code: i64,
}

fn clamp01_f32(x: f32) -> f32 {
    if x < 0.0 {
        return 0.0
    }
    if x > 1.0 {
        return 1.0
    }
    x
}

fn clamp01_f64(x: f64) -> f64 {
    if x < 0.0 {
        return 0.0
    }
    if x > 1.0 {
        return 1.0
    }
    x
}

fn to_u8_byte(v: f32) -> u8 {
    let c = clamp01_f32(v)
    let scaled = (c * 255.0 + 0.5).truncated_to_i64()
    if scaled < 0 {
        return 0u8
    }
    if scaled > 255 {
        return 255u8
    }
    scaled.wrapping_to_u8()
}

fn skip_ppm_ws_and_comments(data: Slice[u8], start: usize) -> usize {
    let n = data.len()
    var i = start
    while i < n {
        let c = data[i]
        if c == 32u8 || c == 9u8 || c == 10u8 || c == 13u8 {
            i += 1usize
        } else if c == 35u8 {
            // '#' comment until newline
            while i < n && data[i] != 10u8 {
                i += 1usize
            }
        } else {
            break
        }
    }
    i
}

fn parse_ppm_uint(data: Slice[u8], start: usize) -> Result[(usize, usize), ImgError] {
    let n = data.len()
    var i = skip_ppm_ws_and_comments(data, start)
    if i >= n || data[i] < 48u8 || data[i] > 57u8 {
        return Err(ImgError(code: 2))
    }
    var val: usize = 0usize
    while i < n && data[i] >= 48u8 && data[i] <= 57u8 {
        val = val * 10usize + (data[i] - 48u8).to_usize()
        i += 1usize
    }
    Ok((i, val))
}

/// Decodes a binary PPM (`P6`) byte slice into an `@soa` `Image`.
pub fn decode_ppm(data: Slice[u8]) -> Result[Image, ImgError] {
    let n = data.len()
    if n < 3usize || data[0usize] != 80u8 || data[1usize] != 54u8 {
        // Magic must be "P6"
        return Err(ImgError(code: 1))
    }
    let w_pair = match parse_ppm_uint(data, 2usize) {
        Ok(p) => p,
        Err(e) => return Err(e),
    }
    let h_pair = match parse_ppm_uint(data, w_pair.0) {
        Ok(p) => p,
        Err(e) => return Err(e),
    }
    let max_pair = match parse_ppm_uint(data, h_pair.0) {
        Ok(p) => p,
        Err(e) => return Err(e),
    }
    let w = w_pair.1
    let h = h_pair.1
    let maxv = max_pair.1
    if w == 0usize || h == 0usize || maxv != 255usize {
        return Err(ImgError(code: 3))
    }
    // Exactly one whitespace byte separates header from binary RGB payload
    let payload_start = max_pair.0 + 1usize
    // Divides instead of multiplying, so that a huge size in the header can't wrap around
    if payload_start > n {
        return Err(ImgError(code: 4))
    }
    let payload = data[payload_start..]
    let count = w * h
    let room = payload.len() / 3usize
    if h > room / w || count > room {
        return Err(ImgError(code: 4))
    }
    var pixels = List[Pixel].with_capacity(count)
    let inv255: f32 = 1.0 / 255.0
    var i: usize = 0usize
    while i < count {
        let base = i * 3usize
        let r = payload[base].to_f32() * inv255
        let g = payload[base + 1usize].to_f32() * inv255
        let b = payload[base + 2usize].to_f32() * inv255
        pixels.push(Pixel(r: r, g: g, b: b))
        i += 1usize
    }
    Ok(Image(width: w, height: h, pixels: pixels))
}

/// Encodes an `@soa` `Image` into a binary PPM (`P6`) `Bytes` buffer.
pub fn encode_ppm(img: Image) -> Bytes {
    let w_i64 = img.width.wrapping_to_i64()
    let h_i64 = img.height.wrapping_to_i64()
    let header = f"P6\n{w_i64} {h_i64}\n255\n".to_string()
    let h_bytes = header.as_str().as_bytes()
    let count = img.width * img.height
    assert(count <= img.pixels.len())
    var out = Bytes.with_capacity(h_bytes.len() + count * 3usize)
    out.push_slice(h_bytes)
    var i: usize = 0usize
    while i < count {
        out.push(to_u8_byte(img.pixels[i].r))
        out.push(to_u8_byte(img.pixels[i].g))
        out.push(to_u8_byte(img.pixels[i].b))
        i += 1usize
    }
    out
}

/// Creates a synthetic gradient RGB image for testing and benchmarking.
pub fn make_gradient(w: usize, h: usize) -> Image {
    let count = w * h
    var pixels = List[Pixel].with_capacity(count)
    let inv_w: f32 = if w > 1usize { 1.0 / (w - 1usize).to_f32() } else { 1.0 }
    let inv_h: f32 = if h > 1usize { 1.0 / (h - 1usize).to_f32() } else { 1.0 }
    var y: usize = 0usize
    while y < h {
        let gf = y.to_f32() * inv_h
        var x: usize = 0usize
        while x < w {
            let rf = x.to_f32() * inv_w
            let bf: f32 = 1.0 - 0.5 * (rf + gf)
            pixels.push(Pixel(r: rf, g: gf, b: bf))
            x += 1usize
        }
        y += 1usize
    }
    Image(width: w, height: h, pixels: pixels)
}

// ---------------------------------------------------------------------------
// 1. Grayscale (BT.709 luma) — @soa + @fast_math
// ---------------------------------------------------------------------------
@fast_math
pub fn filter_grayscale(inout img: Image) {
    let n = img.pixels.len()
    for i in 0usize..n {
        let y = img.pixels[i].r * 0.2126 + img.pixels[i].g * 0.7152 + img.pixels[i].b * 0.0722
        img.pixels[i].r = y
        img.pixels[i].g = y
        img.pixels[i].b = y
    }
}

// ---------------------------------------------------------------------------
// 2. Brightness & Contrast — @soa + @fast_math
// ---------------------------------------------------------------------------
@fast_math
pub fn filter_contrast(inout img: Image, contrast: f32, brightness: f32) {
    let n = img.pixels.len()
    for i in 0usize..n {
        let r = (img.pixels[i].r - 0.5) * contrast + 0.5 + brightness
        let g = (img.pixels[i].g - 0.5) * contrast + 0.5 + brightness
        let b = (img.pixels[i].b - 0.5) * contrast + 0.5 + brightness
        img.pixels[i].r = clamp01_f32(r)
        img.pixels[i].g = clamp01_f32(g)
        img.pixels[i].b = clamp01_f32(b)
    }
}

// ---------------------------------------------------------------------------
// 3. Sepia 3x3 Color Matrix — @soa + @fast_math
// ---------------------------------------------------------------------------
@fast_math
pub fn filter_sepia(inout img: Image) {
    let n = img.pixels.len()
    for i in 0usize..n {
        let r = img.pixels[i].r
        let g = img.pixels[i].g
        let b = img.pixels[i].b
        let nr = r * 0.393 + g * 0.769 + b * 0.189
        let ng = r * 0.349 + g * 0.686 + b * 0.168
        let nb = r * 0.272 + g * 0.534 + b * 0.131
        img.pixels[i].r = clamp01_f32(nr)
        img.pixels[i].g = clamp01_f32(ng)
        img.pixels[i].b = clamp01_f32(nb)
    }
}

// ---------------------------------------------------------------------------
// 4. Separable 5-tap Gaussian Blur [1, 4, 6, 4, 1]/16 — 2D `vector for` + `@fast_math`
// ---------------------------------------------------------------------------
// Each row is a view of `w` values, checked once.
@fast_math
pub fn blur_channel_h(src: List[f64], inout dst: List[f64], w: usize, h: usize) {
    if w < 5usize {
        return
    }
    let inner = w - 4usize
    for y in 0usize..h {
        let from = src[checked y * w..][checked ..w]
        var to = dst.as_slice_mut()[checked y * w..][checked ..w]
        // Copy 2-pixel left/right borders
        to[0usize] = from[0usize]
        to[1usize] = from[1usize]
        to[w - 2usize] = from[w - 2usize]
        to[w - 1usize] = from[w - 1usize]
        vector for x in 0usize..inner {
            to[x + 2usize] = (from[x] + from[x + 1usize] * 4.0 + from[x + 2usize] * 6.0 + from[x + 3usize] * 4.0 + from[x + 4usize]) * 0.0625
        }
    }
}

@fast_math
pub fn blur_channel_v(src: List[f64], inout dst: List[f64], w: usize, h: usize) {
    if h < 5usize {
        return
    }
    // Copy top 2 and bottom 2 rows
    for y in 0usize..2usize {
        let from = src[checked y * w..][checked ..w]
        var to = dst.as_slice_mut()[checked y * w..][checked ..w]
        for x in 0usize..w {
            to[x] = from[x]
        }
    }
    for y in (h - 2usize)..h {
        let from = src[checked y * w..][checked ..w]
        var to = dst.as_slice_mut()[checked y * w..][checked ..w]
        for x in 0usize..w {
            to[x] = from[x]
        }
    }
    for y in 2usize..(h - 2usize) {
        let r0 = src[checked (y - 2usize) * w..][checked ..w]
        let r1 = src[checked (y - 1usize) * w..][checked ..w]
        let r2 = src[checked y * w..][checked ..w]
        let r3 = src[checked (y + 1usize) * w..][checked ..w]
        let r4 = src[checked (y + 2usize) * w..][checked ..w]
        var to = dst.as_slice_mut()[checked y * w..][checked ..w]
        vector for x in 0usize..w {
            to[x] = (r0[x] + r1[x] * 4.0 + r2[x] * 6.0 + r3[x] * 4.0 + r4[x]) * 0.0625
        }
    }
}

pub fn filter_blur(inout img: Image) {
    let w = img.width
    let h = img.height
    let n = w * h
    if w < 5usize || h < 5usize {
        return
    }
    assert(n <= img.pixels.len())
    var ch = List[f64].with_capacity(n)
    var tmp = List[f64].with_capacity(n)
    var out = List[f64].with_capacity(n)
    for i in 0usize..n {
        ch.push(0.0)
        tmp.push(0.0)
        out.push(0.0)
    }

    // Channel R
    for i in 0usize..n { ch[i] = img.pixels[i].r.to_f64() }
    blur_channel_h(ch, &tmp, w, h)
    blur_channel_v(tmp, &out, w, h)
    for i in 0usize..n { img.pixels[i].r = out[i].to_f32() }

    // Channel G
    for i in 0usize..n { ch[i] = img.pixels[i].g.to_f64() }
    blur_channel_h(ch, &tmp, w, h)
    blur_channel_v(tmp, &out, w, h)
    for i in 0usize..n { img.pixels[i].g = out[i].to_f32() }

    // Channel B
    for i in 0usize..n { ch[i] = img.pixels[i].b.to_f64() }
    blur_channel_h(ch, &tmp, w, h)
    blur_channel_v(tmp, &out, w, h)
    for i in 0usize..n { img.pixels[i].b = out[i].to_f32() }
}

// ---------------------------------------------------------------------------
// 5. 3x3 Sobel Edge Detector — 2D `vector for` + `@fast_math`
// ---------------------------------------------------------------------------
@fast_math
pub fn sobel_luma(luma: List[f64], inout out: List[f64], w: usize, h: usize) {
    if w < 3usize || h < 3usize {
        return
    }
    assert(h <= luma.len() / w)
    assert(h <= out.len() / w)
    let inner = w - 2usize
    for y in 1usize..(h - 1usize) {
        let t0 = (y - 1usize) * w
        let t1 = t0 + 1usize
        let t2 = t0 + 2usize
        let m0 = y * w
        let m1 = m0 + 1usize
        let m2 = m0 + 2usize
        let b0 = (y + 1usize) * w
        let b1 = b0 + 1usize
        let b2 = b0 + 2usize
        vector for x in 0usize..inner {
            let gx = (luma[t2 + x] - luma[t0 + x]) + (luma[m2 + x] - luma[m0 + x]) * 2.0 + (luma[b2 + x] - luma[b0 + x])
            let gy = (luma[b0 + x] - luma[t0 + x]) + (luma[b1 + x] - luma[t1 + x]) * 2.0 + (luma[b2 + x] - luma[t2 + x])
            out[m1 + x] = sqrt(gx * gx + gy * gy)
        }
    }
}

pub fn filter_sobel(inout img: Image) {
    let w = img.width
    let h = img.height
    let n = w * h
    assert(n <= img.pixels.len())
    var luma = List[f64].with_capacity(n)
    var edges = List[f64].with_capacity(n)
    for i in 0usize..n {
        let y = img.pixels[i].r.to_f64() * 0.2126 + img.pixels[i].g.to_f64() * 0.7152 + img.pixels[i].b.to_f64() * 0.0722
        luma.push(y)
        edges.push(0.0)
    }
    sobel_luma(luma, &edges, w, h)
    for i in 0usize..n {
        let v = clamp01_f64(edges[i]).to_f32()
        img.pixels[i].r = v
        img.pixels[i].g = v
        img.pixels[i].b = v
    }
}
