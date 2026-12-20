;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: LicenseRef-MITNC-1.0
;;;
;;; Channel worker for the parallel updater.
;;;
;;; Mode 1 (GC_CHANNEL_NAME set): resolve, authenticate and prefetch one
;;; named channel through Guix's own channel machinery and print
;;; "<name> <commit>" on stdout.
;;;
;;; Mode 2 (GC_CHANNEL_NAME unset): evaluate the channels file and list
;;; every declared channel as "<name> floating|pinned", so the caller can
;;; enumerate the full update without re-implementing channels.scm.

(use-modules (guix channels)
             (guix store)
             (ice-9 format)
             (srfi srfi-1))

(define gc-channels-file (getenv "GC_CHANNELS_FILE"))
(define gc-channel-name (getenv "GC_CHANNEL_NAME"))

(define (list-channels file)
  (let ((all-channels (load file)))
    (unless (list? all-channels)
      (format (current-error-port) "channels 文件没有返回频道列表~%")
      (exit 1))
    (let loop ((rest all-channels)
               (seen 0))
      (if (null? rest)
          (when (= seen 0)
            (format (current-error-port) "channels 文件里没有任何频道~%")
            (exit 1))
          (let ((c (car rest)))
            (if (channel? c)
                (begin
                  (format #t "~a ~a~%" (channel-name c)
                          (if (channel-commit c) "pinned" "floating"))
                  (loop (cdr rest) (+ seen 1)))
                (loop (cdr rest) seen)))))))

(define (resolve-channel file name)
  (let* ((all-channels (load file))
         (want (string->symbol name))
         (target (find (lambda (c)
                         (and (channel? c) (eq? (channel-name c) want)))
                       all-channels)))
    (unless target
      (format (current-error-port) "频道 ~a 不在 ~a 中~%" name file)
      (exit 2))
    (with-store store
      (let* ((instances (latest-channel-instances store (list target)
                                                  #:authenticate? #t))
             (instance (find (lambda (i)
                               (eq? (channel-name (channel-instance-channel i)) want))
                             instances)))
        (unless instance
          (format (current-error-port) "频道 ~a 没有解析结果~%" name)
          (exit 1))
        (format #t "~a ~a~%" name (channel-instance-commit instance))))))

(define (main)
  (unless gc-channels-file
    (format (current-error-port) "频道解析器缺少 GC_CHANNELS_FILE~%")
    (exit 2))
  (if (or (not gc-channel-name) (string-null? gc-channel-name))
      (list-channels gc-channels-file)
      (resolve-channel gc-channels-file gc-channel-name)))

(catch #t
       (lambda () (main))
       (lambda (key . args)
         (format (current-error-port) "频道解析失败: ~a ~s~%" key args)
         (exit 1)))
