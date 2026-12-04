;;; Mini channel: games.
(define-module (gnu packages games))

(define-public alpha
  (package
    (name "alpha")
    (version "1.0")
    (build-system gnu-build-system)
    (inputs (list zlib ncurses))
    (propagated-inputs (list libfoo))
    (native-inputs (list pkg-config))
    (home-page "https://example.org/alpha")
    (synopsis "Alpha adventure game")
    (description
     "Alpha is a game with @code{levels} and the @command{alpha} command.")
    (license (list license:gpl3+ license:expat))))

(define-public beta
  (package/inherit alpha
    (version "2.0")
    (synopsis "Beta adventure game")
    (description "Beta is the @file{beta} variant of Alpha.")
    (license license:expat)))

(define-public alpha-old alpha)
