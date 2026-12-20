(append (list (channel
               (inherit (car %default-channels))
               (branch "master")))
        %default-channels)
