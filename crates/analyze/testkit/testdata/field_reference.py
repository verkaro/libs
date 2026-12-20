"""Writes field_reference.txt, what `field`'s closed forms are held to: covariances and a mouth's direct sound from
moldymike's reference/array_reference.py, which sums 20,000 plane waves. Needs numpy.
Run: python3 field_reference.py PATH/TO/moldymike/reference > field_reference.txt"""
import sys
sys.path.insert(0, sys.argv[1])
import array_reference as a
eight = [a.close(0.6)] + a.PAIR + a.OMNI + a.SIDE + a.RING
print("# array_reference.py's noise() with no hiss, and voice(), for the eight mics of its `eight`.")
print("# R hz i j re im, i <= j; then V hz i re im, against mic 0's.")
for f in (50, 100, 200, 400, 500):
    R, d = a.noise(eight, f, 400), a.voice(eight, f)
    for i in range(8):
        for j in range(i, 8): print("R", f, i, j, "%.6f %.6f" % (R[i, j].real, R[i, j].imag))
    for i in range(8): print("V", f, i, "%.6f %.6f" % (d[i].real, d[i].imag))
