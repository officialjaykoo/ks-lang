use imgproc

fn main() {
    let io = BlockingIo.new()
    let argv = io.args()
    if argv.len() < 4usize {
        io.println("usage: ks_imgproc <grayscale|contrast|sepia|blur|sobel> <in.ppm> <out.ppm>")
        return
    }
    let filter = argv[1usize].as_str()
    let in_path = argv[2usize].as_str()
    let out_path = argv[3usize].as_str()

    let raw = match io.read_file_bytes(in_path) {
        Ok(b) => b,
        Err(_) => {
            io.println("error: failed to read input PPM")
            return
        }
    }
    var img = match imgproc.decode_ppm(raw.as_slice()) {
        Ok(im) => im,
        Err(e) => {
            let c = e.code
            let msg = f"error: invalid PPM (code={c})".to_string()
            io.println(msg.as_str())
            return
        }
    }

    if filter == "grayscale" {
        imgproc.filter_grayscale(&img)
    } else if filter == "contrast" {
        imgproc.filter_contrast(&img, 1.25, 0.05)
    } else if filter == "sepia" {
        imgproc.filter_sepia(&img)
    } else if filter == "blur" {
        imgproc.filter_blur(&img)
    } else if filter == "sobel" {
        imgproc.filter_sobel(&img)
    } else {
        io.println("error: unknown filter (expected grayscale|contrast|sepia|blur|sobel)")
        return
    }

    let encoded = imgproc.encode_ppm(img)
    match io.write_file_bytes(out_path, encoded.as_slice()) {
        Ok(_) => {
            let w = img.width.wrapping_to_i64()
            let h = img.height.wrapping_to_i64()
            let msg = f"ok: {filter} {w}x{h}".to_string()
            io.println(msg.as_str())
        }
        Err(_) => {
            io.println("error: failed to write output PPM")
        }
    }
}
