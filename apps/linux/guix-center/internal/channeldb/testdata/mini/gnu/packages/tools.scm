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

(define-public epsilon
  (let ((extra "readme.txt"))
    (package
      (name "epsilon")
      (version "5.0")
      (build-system trivial-build-system)
      (home-page "https://example.org/epsilon")
      (synopsis "Epsilon packaged inside a let")
      (description "Epsilon computes its inputs in a let body.")
      (license license:expat))))
