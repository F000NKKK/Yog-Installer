if (typeof document !== "undefined") {
  if (!document.doctype) {
    document.insertBefore(document.implementation.createDocumentType("html", "", ""), document.documentElement);
  }
  // Happy DOM does not implement Document.compatMode. Reflect the HTML5
  // doctype in the test document instead of sending a false quirks signal to
  // KaTeX. A native browser's own implementation is never replaced.
  if (typeof document.compatMode === "undefined") {
    Object.defineProperty(document, "compatMode", {
      configurable: true,
      get() {
        const type = document.doctype;
        return type?.name.toLowerCase() === "html" && !type.publicId && !type.systemId ? "CSS1Compat" : "BackCompat";
      },
    });
  }
}
