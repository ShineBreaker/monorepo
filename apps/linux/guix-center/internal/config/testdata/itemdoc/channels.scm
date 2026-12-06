(append (list (channel
               (inherit (car %default-channels))
               (name "guix")
               (branch "master")))
        %default-channels)
