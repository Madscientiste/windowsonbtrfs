# type into a VM with a French AZERTY layout (qcodes are US key positions)
import os, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import qmp
M={'a':['q'],'q':['a'],'z':['w'],'w':['z'],'m':['semicolon'],' ':['spc'],'-':['6'],':':['dot'],'.':['shift','comma'],'\\':['alt_r','8'],',':['m'],'_':['8'],'/':['shift','dot'],'"':['3'],'(':['5'],')':['minus'],"'":['4'],'=':['equal'],'*':['backslash'],'$':['bracket_right'],'|':['alt_r','6'],'{':['alt_r','4'],'}':['alt_r','equal'],';':['comma'],'>':['shift','less']}
def press(f,ks): qmp.cmd(f,'send-key',keys=[{'type':'qcode','data':k} for k in ks]); time.sleep(.13)
def text(f,t):
    for c in t:
        if c.isdigit(): press(f,['shift',c])
        elif c.isupper(): press(f,['shift']+M.get(c.lower(),[c.lower()]))
        else: press(f,M.get(c,[c]))
if __name__=='__main__':
    f=qmp.connect(sys.argv[1])
    for a in sys.argv[2:]:
        if a.startswith('+'): press(f,a[1:].split('+'))
        elif a.startswith('~'): time.sleep(float(a[1:]))
        else: text(f,a)
    f.close()
