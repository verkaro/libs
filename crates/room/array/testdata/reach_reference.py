"""Writes reach_reference.txt, what room-array's reach is held to, from moldymike's reference/array_reference.py: the
tables of its BRIEF-moldymike.md, unrounded. Needs numpy.
Run: python3 reach_reference.py PATH/TO/moldymike/reference > reach_reference.txt"""
import sys
sys.path.insert(0, sys.argv[1])
import array_reference as a
rigs = {"one": lambda p: [a.close(p)] + a.PAIR[:1], "pair": lambda p: [a.close(p)] + a.PAIR,
        "omni": lambda p: [a.close(p)] + a.PAIR + a.OMNI,
        "eight": lambda p: [a.close(p)] + a.PAIR + a.OMNI + a.SIDE + a.RING}
print("# F rig p margin hz ceiling reach, with no limit on stray")
for rig, p in (("one", .5), ("pair", .5), ("omni", .5), ("pair", .6), ("omni", .6), ("pair", .7), ("omni", .7), ("pair", .37), ("omni", .37)):
    for m in (25, 10):
        for f in (50, 100, 150, 200, 300, 400): print("F", rig, p, m, f, "%.4f %.4f" % a.ceiling_reach(rigs[rig](p), f, m))
print("# L limit margin hz reach stray, all eight, the anchor's p 0.6")
for m in (25, 35):
    for lim in (None, 8, 6, 5, 4, 3):
        for f in (60, 100, 150, 200, 300, 400, 500): print("L", lim, m, f, "%.4f %.4f" % a.bounded(rigs["eight"](.6), f, lim, m)[:2])
