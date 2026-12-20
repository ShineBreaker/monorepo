;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: LicenseRef-MITNC-1.0
;;;
;;; Build-tree event runner for guix-center. Run inside `guix repl`:
;;; reads GC_TREE_DRVS / GC_TREE_* options from the environment, builds
;;; the derivations through Guix's own build-event machinery and writes
;;; one JSON event per line to stdout. Standard error carries diagnostics.

(use-modules (guix store)
             (guix derivations)
             (guix status)
             (ice-9 match)
             (ice-9 format)
             (srfi srfi-1)
             (srfi srfi-13))

(define (json-escape s)
  (if (not (string? s))
      ""
      (call-with-output-string
        (lambda (port)
          (string-for-each
           (lambda (c)
             (case c
               ((#\") (display "\\\"" port))
               ((#\\) (display "\\\\" port))
               ((#\newline) (display "\\n" port))
               ((#\return) (display "\\r" port))
               ((#\tab) (display "\\t" port))
               (else
                (if (char<? c #\space)
                    (format port "\\u~4,'0x" (char->integer c))
                    (display c port)))))
           s)))))

(define (jstr s)
  (string-append "\"" (json-escape s) "\""))

(define (jnum n)
  (number->string (inexact->exact (truncate n))))

(define (emit line)
  (display line (current-output-port))
  (newline (current-output-port))
  (force-output (current-output-port)))

(define (env-set? name)
  (let ((v (getenv name)))
    (and v (not (string=? v "")) (not (string=? v "0")))))

(define (env-int name)
  (let ((v (getenv name)))
    (and v (string->number v))))

(define (env-str name)
  (let ((v (getenv name)))
    (and v (not (string=? v "")) v)))

(define (emit-event event)
  (match event
    (('build-started drv _ system log-file pid . _)
     (emit (string-append
            "{\"event\":\"build-started\",\"drv\":" (jstr drv)
            ",\"system\":" (jstr system)
            ",\"log\":" (jstr log-file)
            ",\"pid\":" (jnum (if (number? pid) pid (if (string? pid) (or (string->number pid) 0) 0)))
            "}")))
    (('build-succeeded drv . _)
     (emit (string-append "{\"event\":\"build-succeeded\",\"drv\":" (jstr drv) "}")))
    (('build-failed drv . _)
     ;; guix 自己在失败时也报这份日志的路径（derivation-log-file），
     ;; build-started 没带来路径的 daemon 由此兜底。
     (emit (string-append "{\"event\":\"build-failed\",\"drv\":" (jstr drv)
                         ",\"log\":" (jstr (or (derivation-log-file drv) ""))
                         "}")))
    (('build-remote drv host . _)
     (emit (string-append "{\"event\":\"build-remote\",\"drv\":" (jstr drv)
                          ",\"host\":" (jstr host) "}")))
    (('download-started item uri size . _)
     (emit (string-append
            "{\"event\":\"download-started\",\"item\":" (jstr item)
            ",\"uri\":" (jstr (if (string? uri) uri (if uri (object->string uri) "")))
            ",\"size\":" (jnum (if (number? size) size 0)) "}")))
    (('download-progress item uri size transferred . _)
     (emit (string-append
            "{\"event\":\"download-progress\",\"item\":" (jstr item)
            ",\"uri\":" (jstr (if (string? uri) uri (if uri (object->string uri) "")))
            ",\"size\":" (jnum (if (number? size) size 0))
            ",\"transferred\":" (jnum (if (number? transferred) transferred 0)) "}")))
    (('download-succeeded item . _)
     (emit (string-append "{\"event\":\"download-succeeded\",\"item\":" (jstr item) "}")))
    (('substituter-started item . _)
     (emit (string-append "{\"event\":\"substituter-started\",\"item\":" (jstr item) "}")))
    (('substituter-succeeded item . _)
     (emit (string-append "{\"event\":\"substituter-succeeded\",\"item\":" (jstr item) "}")))
    (('substituter-failed item . _)
     (emit (string-append "{\"event\":\"substituter-failed\",\"item\":" (jstr item) "}")))
    (('hash-mismatch item . _)
     (emit (string-append "{\"event\":\"hash-mismatch\",\"item\":" (jstr item) "}")))
    (_ #f)))

;; The active set, serialized compactly. GO dedupes on its side; emitting
;; it on every change keeps phase and completion up to date without
;; shipping build-log lines over the wire.
(define (emit-state status)
  (let ((builds (build-status-building status))
        (downloads (build-status-downloading status)))
    (emit
     (string-append
      "{\"event\":\"state\",\"builds\":["
      (string-join
       (map (lambda (b)
              (let ((phase (build-phase b))
                    (completion (build-completion b)))
                (string-append
                 "{\"drv\":" (jstr (build-derivation b))
                 ",\"phase\":" (jstr (if phase (symbol->string phase) ""))
                 ",\"percent\":" (jnum (if completion completion -1))
                 "}")))
            builds)
       ",")
      "],\"downloads\":["
      (string-join
       (map (lambda (d)
              (string-append
               "{\"item\":" (jstr (download-item d))
               ",\"uri\":" (jstr (if (download-uri d)
                                     (if (string? (download-uri d))
                                         (download-uri d)
                                         (object->string (download-uri d)))
                                     ""))
               ",\"size\":" (jnum (or (download-size d) 0))
               ",\"transferred\":" (jnum (or (download-transferred d) 0))
               "}"))
            downloads)
       ",")
      "]}"))))

(define (state-key status)
  (string-append
   (string-join
    (map (lambda (b)
           (string-append (build-derivation b) ":"
                          (if (build-phase b) (symbol->string (build-phase b)) "")
                          ":"
                          (if (build-completion b) (number->string (inexact->exact (round (build-completion b)))) "")))
         (build-status-building status))
    "|")
   "/"
   (string-join
    (map (lambda (d)
           (string-append (download-item d) ":"
                          (number->string (or (download-size d) 0)) ":"
                          (number->string (or (download-transferred d) 0))))
         (build-status-downloading status))
    "|")))

(define last-state-key "")

(define (on-change event old new)
  (emit-event event)
  (let ((k (state-key new)))
    (unless (string=? k last-state-key)
      (set! last-state-key k)
      (emit-state new))))

(define (drv-list)
  (let ((raw (or (getenv "GC_TREE_DRVS") "")))
    (filter (lambda (s) (not (string-null? s))) (string-split raw #\:))))

(define (build-options)
  (append
   (list #:print-build-trace #t
         #:print-extended-build-trace? #t
         #:multiplexed-build-output? #t)
   (if (env-set? "GC_TREE_FALLBACK") (list #:fallback? #t) '())
   (if (env-set? "GC_TREE_NO_SUBSTITUTES") (list #:use-substitutes? #f) '())
   (if (env-set? "GC_TREE_NO_OFFLOAD") (list #:offload? #f) '())
   (if (env-set? "GC_TREE_KEEP_FAILED") (list #:keep-failed? #t) '())
   (if (env-set? "GC_TREE_KEEP_GOING") (list #:keep-going? #t) '())
   (if (env-int "GC_TREE_CORES") (list #:build-cores (env-int "GC_TREE_CORES")) '())
   (if (env-int "GC_TREE_MAX_JOBS") (list #:max-build-jobs (env-int "GC_TREE_MAX_JOBS")) '())
   (if (env-int "GC_TREE_TIMEOUT") (list #:timeout (env-int "GC_TREE_TIMEOUT")) '())
   (if (env-int "GC_TREE_MAX_SILENT_TIME") (list #:max-silent-time (env-int "GC_TREE_MAX_SILENT_TIME")) '())
   (if (env-int "GC_TREE_ROUNDS") (list #:rounds (env-int "GC_TREE_ROUNDS")) '())
   (if (env-int "GC_TREE_MAX_LOG_SIZE") (list #:max-log-size (env-int "GC_TREE_MAX_LOG_SIZE")) '())
   (if (env-str "GC_TREE_SUBSTITUTE_URLS")
       (list #:substitute-urls (env-str "GC_TREE_SUBSTITUTE_URLS"))
       '())))

(define (main)
  (let ((drvs (drv-list)))
    (when (null? drvs)
      (format (current-error-port) "构建树运行器: 没有派生文件~%")
      (exit 2))
    (with-store store
      (apply set-build-options store (build-options))
      (parameterize ((current-build-output-port
                      (build-event-output-port (build-status-updater on-change))))
        (build-derivations store drvs)))))

(catch #t
       (lambda () (main))
       (lambda (key . args)
         ;; store 协议错误只报它的 message，与 guix 命令行一致；构建失败的
         ;; message 是「build of `/gnu/store/….drv' failed」，其余形态照原样。
         (match args
           (((? store-protocol-error? e))
            (format (current-error-port) "构建树运行器失败: ~a~%"
                    (store-protocol-error-message e)))
           (_ (format (current-error-port) "构建树运行器失败: ~a ~s~%" key args)))
         (exit 1)))
