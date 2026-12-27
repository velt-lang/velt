import sys; V,n,out=sys.argv[1:4]; sys.argv=['x']; exec(open('/home/user/b/ss/fp.py').read().split("if __name__")[0])
build(V,n,'a'); build(V,n,'b'); build(V,n,'cg',out)
