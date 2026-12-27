import sys; s=open('/home/user/b9/statx.py').read(); s=s.replace("K={c:","XENV['VELT_LOWER_PROFILE']='1'\nK={c:",1).replace("out/statx-","out/prof-"); exec(s)
