;;; 机器档案选择器：字面 %machine-id 拼出档案路径并 load。
(define %machine-id "redmi")

(load (string-append (dirname (current-filename))
                     "/machines/" %machine-id ".scm"))
