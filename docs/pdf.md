# PDF documents

`pdf` writes pictures, such as ones from `still` or `capture`, as a multi-page PDF document. `pdf_android` does the work with
Android's own `PdfDocument`, so it needs no outside library or permission.

```
use pdf

let first = still(Summary(day), width: 595, height: 842) else fail
let second = still(Details(day), width: 595, height: 842) else fail
let doc = Pdf.from_images([first.image, second.image], name: "report.pdf") else fail
Share.send_image(doc.name, doc.mime, doc.file) else fail
```

- `Pdf.from_images(pages, name: "document.pdf", page_size: nil)` writes one page for each picture, in order. A picture over
  `pdf.max_side` on a side is refused.
- With `page_size` nil, each page is the size of its picture. `pdf.A4` is `595 × 842` points and `pdf.Letter` is `612 × 792`.
  Any `pdf.PageSize { width, height }` works, and the picture fits in it without stretching.
- `pages` is `[Image]`, so a `private Image` from `Pick` or `Camera` does not pass. Show it on a screen and `capture` it,
  or use `still`, which also refuses private values.
- The result is `PdfFile { name, mime: "application/pdf", size, file: private Image }`. `file` works with `Share.send_image`,
  `Http.put`, `Http.upload` and `image(file, about: "Report")`.
- The file stays in the app's private `cacheDir/pdf` until the cache removes the oldest. The name is for people only and
  never becomes a file name: an empty or blank name, a path, `..`, control characters or more than 120 characters fails.
- Empty documents, more than `pdf.max_pages` pages, unreadable or missing pictures, and limits outside their settings fail
  with `.Failed`; no space in the cache or disk beneath `pdf.reserve` fails with `.Full`.

| Setting | Default | Means |
|---|---|---|
| `pdf.cache` | 32 MB | Space for finished documents, oldest removed first |
| `pdf.reserve` | 50 MB | Free disk space to leave in the cache |
| `pdf.max_pages` | 100 | Most pages in one document |
| `pdf.max_side` | 4096 | Longest side of a picture or page, in pixels or points |

Change them in `app.drip` (`settings pdf { max_pages: 20  cache: 64 MB }`) or for one call with `limits: pdf.Limits { }`.
In tests and `drip sim`, `test answer Pdf` checks the same limits and gives a `PdfFile`.
