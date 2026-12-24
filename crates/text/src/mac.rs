//! What macOS reads and draws. The only file here that needs `unsafe`: it
//! calls Apple's frameworks, which own the memory they give back.

use std::path::Path;
use std::process::{Command, Stdio};

use objc2::AnyThread as _;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_foundation::{
    CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage,
    CGImageAlphaInfo,
};
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
use objc2_image_io::{
    CGImageDestination, CGImageSource, kCGImageSourceCreateThumbnailFromImageAlways,
    kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceThumbnailMaxPixelSize,
};
use objc2_pdf_kit::{PDFDisplayBox, PDFDocument, PDFPage};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequestTextRecognitionLevel};

use crate::{Format, How, Part, TextError};

/// A page with fewer words than this may be a scan with only a stamp or a
/// page number on it, so its image is read too.
const FEW_WORDS: usize = 5;
/// Pixels per point when a page is read: 216 per inch.
const READ_SCALE: f64 = 3.0;
/// Pixels on the longest side of a drawn page: enough for small print, and
/// about what Claude looks at.
const DRAWN_PIXELS: f64 = 2_000.0;
/// Pixels on the longest side of a photo when it is read.
const PHOTO_PIXELS: i64 = 4_000;
/// No page is drawn larger than this, whatever the file says its size is.
const MOST_PIXELS: f64 = 6_000.0;

const PDF: TextError = TextError::Damaged("PDF");
const IMAGE: TextError = TextError::Damaged("image");

pub(crate) fn pdf(path: &Path) -> Result<Vec<Part>, TextError> {
    let document = open_pdf(path)?;
    // SAFETY: the document was opened, and is only used here.
    let pages = unsafe { document.pageCount() };
    (0..pages)
        // A long book would otherwise keep every page in memory.
        .map(|n| autoreleasepool(|_| pdf_page(&document, n)))
        .collect()
}

pub(crate) fn image(path: &Path) -> Result<Vec<Part>, TextError> {
    let image = upright(path, PHOTO_PIXELS)?;
    Ok(vec![recognised(recognise(&image)?)])
}

/// Word files go through the converter that comes with macOS.
pub(crate) fn word(path: &Path) -> Result<Vec<Part>, TextError> {
    std::fs::File::open(path)?;
    // A path that starts with a dash would be taken for an option.
    let path = std::path::absolute(path)?;
    let out = Command::new("/usr/bin/textutil")
        .args(["-convert", "txt", "-encoding", "UTF-8", "-stdout"])
        .arg(path)
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(TextError::Damaged("Word file"));
    }
    let text = crate::tidy(&String::from_utf8_lossy(&out.stdout));
    Ok(vec![Part::embedded(None, text.trim().to_owned())])
}

pub(crate) fn draw(
    path: &Path,
    format: Format,
    page: usize,
    to: &Path,
) -> Result<(usize, usize), TextError> {
    let image = if format == Format::Pdf {
        let document = open_pdf(path)?;
        // SAFETY: the document was opened, and is only used here.
        let pages = unsafe { document.pageCount() };
        if page == 0 || page > pages {
            return Err(TextError::NoPage(pages));
        }
        let page = page_at(&document, page - 1)?;
        let size = page_size(&page);
        drawn(&page, DRAWN_PIXELS / size.width.max(size.height))?
    } else {
        if page != 1 {
            return Err(TextError::NoPage(1));
        }
        #[allow(clippy::cast_possible_truncation)]
        upright(path, DRAWN_PIXELS as i64)?
    };
    save(&image, to)?;
    Ok((CGImage::width(Some(&image)), CGImage::height(Some(&image))))
}

fn open_pdf(path: &Path) -> Result<Retained<PDFDocument>, TextError> {
    std::fs::File::open(path)?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().ok_or(PDF)?));
    // SAFETY: a new document from a file URL; `None` if it is not a PDF.
    let document = unsafe { PDFDocument::initWithURL(PDFDocument::alloc(), &url) }.ok_or(PDF)?;
    // SAFETY: the document was opened, and is only used here.
    if unsafe { document.isLocked() } {
        return Err(TextError::Locked);
    }
    Ok(document)
}

fn page_at(document: &PDFDocument, index: usize) -> Result<Retained<PDFPage>, TextError> {
    // SAFETY: an index past the end gives `None`.
    unsafe { document.pageAtIndex(index) }.ok_or(PDF)
}

fn pdf_page(document: &PDFDocument, index: usize) -> Result<Part, TextError> {
    let page = page_at(document, index)?;
    // SAFETY: the page belongs to a document that is still open.
    let text = unsafe { page.string() }.map_or_else(String::new, |s| s.to_string());
    let text = crate::tidy(&text);
    let words = |text: &str| text.split_whitespace().count();
    if words(&text) >= FEW_WORDS {
        return Ok(Part::embedded(None, text));
    }
    let image = drawn(&page, READ_SCALE)?;
    let seen = recognise(&image)?;
    Ok(if words(&seen) > words(&text) {
        recognised(seen)
    } else {
        Part::embedded(None, text)
    })
}

fn recognised(text: String) -> Part {
    let how = if text.trim().is_empty() {
        How::Nothing
    } else {
        How::Recognised
    };
    Part {
        heading: None,
        text,
        how,
    }
}

/// The page's size in points as it is seen, turned if the file says so.
fn page_size(page: &PDFPage) -> CGSize {
    // SAFETY: the page belongs to a document that is still open.
    let (bounds, turned) = unsafe {
        (
            page.boundsForBox(PDFDisplayBox::CropBox),
            page.rotation() % 180 != 0,
        )
    };
    let (width, height) = (bounds.size.width.max(1.0), bounds.size.height.max(1.0));
    if turned {
        CGSize::new(height, width)
    } else {
        CGSize::new(width, height)
    }
}

/// The page on white, with this many pixels per point.
fn drawn(page: &PDFPage, scale: f64) -> Result<CFRetained<CGImage>, TextError> {
    let size = page_size(page);
    let scale = scale.min(MOST_PIXELS / size.width.max(size.height));
    let pixels = CGSize::new(
        (size.width * scale).ceil().max(1.0),
        (size.height * scale).ceil().max(1.0),
    );
    let space = CGColorSpace::new_device_rgb().ok_or(PDF)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (width, height) = (pixels.width as usize, pixels.height as usize);
    // SAFETY: without memory of our own, the system makes and frees it.
    let context = unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            width,
            height,
            8,
            0,
            Some(&space),
            CGImageAlphaInfo::NoneSkipLast.0,
        )
    }
    .ok_or(PDF)?;
    CGContext::set_gray_fill_color(Some(&context), 1.0, 1.0);
    CGContext::fill_rect(Some(&context), CGRect::new(CGPoint::new(0.0, 0.0), pixels));
    CGContext::scale_ctm(Some(&context), scale, scale);
    // SAFETY: the page and the context both live until this returns.
    unsafe { page.drawWithBox_toContext(PDFDisplayBox::CropBox, &context) };
    CGBitmapContextCreateImage(Some(&context)).ok_or(PDF)
}

/// A photo or scan the right way up, at most this many pixels on its longest
/// side.
fn upright(path: &Path, most: i64) -> Result<CFRetained<CGImage>, TextError> {
    std::fs::File::open(path)?;
    let url = CFURL::from_file_path(path).ok_or(IMAGE)?;
    // SAFETY: these are constants of the system.
    let keys = unsafe {
        [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceThumbnailMaxPixelSize,
        ]
    };
    let yes: &CFType = CFBoolean::new(true);
    let most = CFNumber::new_i64(most);
    let options = CFDictionary::<CFString, CFType>::from_slices(&keys, &[yes, yes, most.as_ref()]);
    // SAFETY: the options are the ones this call takes, with values of the
    // right types; an unreadable file gives `None`.
    unsafe {
        let source = CGImageSource::with_url(&url, None).ok_or(IMAGE)?;
        source.thumbnail_at_index(0, Some(options.as_opaque()))
    }
    .ok_or(IMAGE)
}

/// The words in an image, line by line, from the top as Vision orders them.
fn recognise(image: &CGImage) -> Result<String, TextError> {
    autoreleasepool(|_| {
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        // Correction would turn an unusual word or number into a usual one.
        request.setUsesLanguageCorrection(false);
        // SAFETY: there are no options, so none of a wrong type.
        let handler = unsafe {
            VNImageRequestHandler::initWithCGImage_options(
                VNImageRequestHandler::alloc(),
                image,
                &NSDictionary::new(),
            )
        };
        handler
            .performRequests_error(&NSArray::from_slice(&[request.as_ref()]))
            .map_err(|_| TextError::Damaged("page: recognising its text failed"))?;
        let lines = request.results().map_or_else(Vec::new, |found| {
            found
                .iter()
                .filter_map(|line| line.topCandidates(1).firstObject())
                .map(|text| text.string().to_string())
                .collect()
        });
        Ok(lines.join("\n"))
    })
}

fn save(image: &CGImage, to: &Path) -> Result<(), TextError> {
    // Made first, and only for the owner: ImageIO would use the usual
    // permissions, and would replace a file that is there.
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(to)?;
    let written = write_png(image, to);
    if !written {
        std::fs::remove_file(to)?;
        return Err(std::io::Error::other("the image could not be written").into());
    }
    Ok(std::fs::set_permissions(
        to,
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )?)
}

fn write_png(image: &CGImage, to: &Path) -> bool {
    let Some(url) = CFURL::from_file_path(to) else {
        return false;
    };
    // SAFETY: one image is announced and one added, without options.
    unsafe {
        let Some(out) =
            CGImageDestination::with_url(&url, &CFString::from_static_str("public.png"), 1, None)
        else {
            return false;
        };
        out.add_image(image, None);
        out.finalize()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PDF with these pages. Each is what is drawn, and what is added to
    /// its description, such as a rotation. `image` is a JPEG any page can
    /// draw as `/I`.
    fn pdf_of(pages: &[(&str, &str)], image: Option<(&[u8], usize, usize)>) -> Vec<u8> {
        let mut objects: Vec<Vec<u8>> = Vec::new();
        let kids: Vec<String> = (0..pages.len())
            .map(|i| format!("{} 0 R", 5 + i * 2))
            .collect();
        objects.push(b"<</Type/Catalog/Pages 2 0 R>>".to_vec());
        objects.push(
            format!(
                "<</Type/Pages/Kids[{}]/Count {}>>",
                kids.join(" "),
                pages.len()
            )
            .into_bytes(),
        );
        objects.push(b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_vec());
        let (bytes, width, height) = image.unwrap_or((&[], 1, 1));
        let mut jpeg = format!(
            "<</Type/XObject/Subtype/Image/Width {width}/Height {height}/ColorSpace/DeviceRGB\
             /BitsPerComponent 8/Filter/DCTDecode/Length {}>>stream\n",
            bytes.len()
        )
        .into_bytes();
        jpeg.extend(bytes);
        jpeg.extend(b"\nendstream");
        objects.push(jpeg);
        for (i, (drawing, more)) in pages.iter().enumerate() {
            objects.push(
                format!(
                    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 200]/Contents {} 0 R{more}\
                     /Resources<</Font<</F 3 0 R>>/XObject<</I 4 0 R>>>>>>",
                    6 + i * 2
                )
                .into_bytes(),
            );
            objects.push(
                format!("<</Length {}>>stream\n{drawing}\nendstream", drawing.len()).into_bytes(),
            );
        }
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for (i, object) in objects.iter().enumerate() {
            use std::fmt::Write as _;
            writeln!(table, "{:010} 00000 n ", out.len()).unwrap();
            out.extend(format!("{} 0 obj\n", i + 1).bytes());
            out.extend(object);
            out.extend(b"\nendobj\n");
        }
        let at = out.len();
        out.extend(table.bytes());
        out.extend(
            format!(
                "trailer<</Size {}/Root 1 0 R>>\nstartxref\n{at}\n%%EOF",
                objects.len() + 1
            )
            .bytes(),
        );
        out
    }

    const WORDS: &str = "BT /F 20 Tf 20 120 Td (Easy running builds the base) Tj ET";

    fn file(tmp: &tempfile::TempDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = tmp.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn a_pdf_is_read_page_by_page_and_a_blank_page_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        let path = file(&tmp, "a.pdf", &pdf_of(&[(WORDS, ""), ("", "")], None));
        let parts = crate::read(&path, "pdf").unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].text.trim(), "Easy running builds the base");
        assert_eq!(parts[0].how, How::Embedded);
        assert_eq!((parts[1].text.as_str(), parts[1].how), ("", How::Nothing));
    }

    #[test]
    fn a_scan_is_recognised_as_an_image_and_inside_a_pdf() {
        let tmp = tempfile::tempdir().unwrap();
        let page = file(&tmp, "a.pdf", &pdf_of(&[(WORDS, "")], None));
        let png = tmp.path().join("scan.png");
        let (width, height) = crate::draw(&page, "pdf", 1, &png).unwrap();
        assert_eq!((width, height), (2_000, 1_000));
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(&png).unwrap().permissions(),
        );
        assert_eq!(mode & 0o777, 0o600);
        let seen = crate::read(&png, "png").unwrap();
        assert_eq!(seen[0].how, How::Recognised);
        assert_eq!(seen[0].text, "Easy running builds the base");

        let jpeg = tmp.path().join("scan.jpg");
        let converted = Command::new("/usr/bin/sips")
            .args(["-s", "format", "jpeg"])
            .arg(&png)
            .arg("--out")
            .arg(&jpeg)
            .output()
            .unwrap();
        assert!(converted.status.success());
        let bytes = std::fs::read(&jpeg).unwrap();
        // The scan fills the page, and a stamp is the only real text.
        let drawing = "q 400 0 0 200 0 0 cm /I Do Q BT /F 8 Tf 5 5 Td (Page 1) Tj ET";
        let scan = file(
            &tmp,
            "scan.pdf",
            &pdf_of(&[(drawing, "")], Some((&bytes, width, height))),
        );
        let parts = crate::read(&scan, "pdf").unwrap();
        assert_eq!(parts[0].how, How::Recognised);
        assert!(parts[0].text.starts_with("Easy running builds the base"));
    }

    #[test]
    fn a_turned_or_cropped_page_is_drawn_as_it_is_seen() {
        let tmp = tempfile::tempdir().unwrap();
        // Written sideways, and turned upright by the page's rotation.
        let sideways = "BT /F 20 Tf 0 1 -1 0 200 10 Tm (Hold for forty) Tj ET";
        let cropped = "BT /F 20 Tf 120 120 Td (Hold for forty) Tj ET";
        let path = file(
            &tmp,
            "a.pdf",
            &pdf_of(
                &[
                    (sideways, "/Rotate 90"),
                    (cropped, "/CropBox[100 100 300 150]"),
                ],
                None,
            ),
        );
        for (page, size) in [(1, (1_000, 2_000)), (2, (2_000, 500))] {
            let png = tmp.path().join(format!("{page}.png"));
            assert_eq!(crate::draw(&path, "pdf", page, &png).unwrap(), size);
            let seen = crate::read(&png, "png").unwrap();
            assert_eq!(seen[0].text, "Hold for forty", "page {page}");
        }
    }

    #[test]
    fn a_word_file_is_read() {
        let tmp = tempfile::tempdir().unwrap();
        let text = file(
            &tmp,
            "a.txt",
            "Two sets of ten\n\nEvery other day".as_bytes(),
        );
        for ext in ["doc", "docx"] {
            let path = tmp.path().join(format!("a.{ext}"));
            let made = Command::new("/usr/bin/textutil")
                .args(["-convert", ext, "-output"])
                .args([&path, &text])
                .output()
                .unwrap();
            assert!(made.status.success());
            let parts = crate::read(&path, ext).unwrap();
            assert_eq!(parts[0].text, "Two sets of ten\n\nEvery other day");
        }
    }

    #[test]
    fn what_cannot_be_read_says_why() {
        let tmp = tempfile::tempdir().unwrap();
        let bad = file(&tmp, "a.pdf", b"not a pdf");
        assert!(matches!(
            crate::read(&bad, "pdf"),
            Err(TextError::Damaged("PDF"))
        ));
        assert!(matches!(
            crate::read(&bad, "png"),
            Err(TextError::Damaged("image"))
        ));
        let gone = tmp.path().join("gone.pdf");
        assert!(matches!(crate::read(&gone, "pdf"), Err(TextError::Io(_))));
        let one = file(&tmp, "b.pdf", &pdf_of(&[(WORDS, "")], None));
        let to = tmp.path().join("p.png");
        for page in [0, 2] {
            assert!(matches!(
                crate::draw(&one, "pdf", page, &to),
                Err(TextError::NoPage(1))
            ));
        }
        std::fs::write(&to, "mine").unwrap();
        assert!(matches!(
            crate::draw(&one, "pdf", 1, &to),
            Err(TextError::Io(_))
        ));
        assert_eq!(std::fs::read(&to).unwrap(), b"mine");
    }
}
