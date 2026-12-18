;;; 内核包事实枚举：在 guix time-machine 的频道环境里运行，
;;; 输出每个内核变量一行：变量名。判据是 package 属性里的
;;; base-initrd-modules；superseded 是改名遗留别名，*-documentation
;;; 是文档包，都不是内核。
(use-modules (guix packages)
             (guix discovery)
             (srfi srfi-1))

(define mods
  (append-map
   (lambda (dir)
     (catch #t
       (lambda ()
         (filter (lambda (m)
                   (let ((last-part (symbol->string (car (reverse m)))))
                     (or (string=? last-part "linux")
                         (string-prefix? "linux-" last-part))))
                 (scheme-modules* dir)))
       (lambda _ '())))
   (filter (lambda (d) (string-prefix? "/gnu/store" d)) %load-path)))

(define seen (make-hash-table))
(for-each
 (lambda (mod-name)
   (catch #t
     (lambda ()
       (module-for-each
        (lambda (sym var)
          (when (variable-bound? var)
            (let ((p (false-if-exception (variable-ref var))))
              (when (and (package? p)
                         (assq-ref (package-properties p) 'base-initrd-modules)
                         (not (assq-ref (package-properties p) 'superseded))
                         (not (string-suffix? "-documentation" (package-name p)))
                         (not (hash-ref seen sym)))
                (hash-set! seen sym #t)
                (format #t "~a~%" sym)))))
        (resolve-module mod-name)))
     (lambda (key . args)
       (format (current-error-port) "模块 ~a 跳过: ~a~%" mod-name key))))
 mods)
