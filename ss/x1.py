exec(open('/home/user/b/ss/r5.py').read().split("if __name__=='__main__'")[0])
go('rf',None,'off',keep='rf')
for n,s in (('hello',['chat']),('hello',['wsock']),('hello',['todo']),('hello',['whttp']),('hello',['whttp','todo']),('todo',['hello','whttp']),('todo',['chat']),('whttp',['hello','todo']),('chat',['wsock']),('wsock',['chat'])): go(n,s,'off')
