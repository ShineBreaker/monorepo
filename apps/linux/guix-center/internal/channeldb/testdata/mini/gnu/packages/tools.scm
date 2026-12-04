;;; Mini channel: tools.
(define-module (gnu packages tools))

(define-public (gamma "3.0")
  (package
    (name "gamma")
    (version "3.0")
    (build-system cargo-build-system)
    (inputs (cons* openssl (cargo-inputs 'gamma)))
    (home-page "https://example.org/gamma")
    (synopsis "Gamma command line tool")
    (description "Gamma prints values.")))

(define-public delta
  (package
    (name "delta")
    (version "4.0")
    (build-system python-build-system)
    (home-page "https://example.org/delta")
    (synopsis "Ripgrep companion for diffs")
    (description "Delta compares files.")
    (license license:expat)))
