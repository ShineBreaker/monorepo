#| block #| nested |# |#
(define %sample
  (list "a\nb" "q\"q" "back\\slash" "tab\t" "nul\0" "hex\x41;"
        #t #f #true #false 42 -1.5e3 1/2 #x1f #o644
        #\a #\space #\( #\x41
        '(a b) `(c ,d ,@e)
        #~(begin #$(f) #$@(g))
        $#(h)
        #(1 2 3) #vu8(0 1 255)
        (a . b)
        #;(skipped datum)
        #| cb |#))
