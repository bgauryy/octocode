# Deterministic adapter used by transport and editor integration tests.
import json, sys

def send(message):
    body = json.dumps(message).encode()
    sys.stdout.buffer.write(b'Content-Length: %d\r\n\r\n' % len(body) + body)
    sys.stdout.buffer.flush()

configured = False
while True:
    length = None
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            sys.exit(0)
        if line == b'\r\n':
            break
        if line.lower().startswith(b'content-length:'):
            length = int(line.split(b':')[1])
    request = json.loads(sys.stdin.buffer.read(length))
    if request['type'] != 'request':
        continue
    command = request['command']
    body = {}
    if command == 'next' and '--reject-step' in sys.argv:
        send({'type':'response','request_seq':request['seq'],'success':False,'message':'Step refused'})
        continue
    if command == 'initialize':
        body = {'supportsConfigurationDoneRequest': '--no-config-done' not in sys.argv}
    elif command == 'setBreakpoints':
        body = {'breakpoints': [{'verified': True, 'line': b['line']} for b in request['arguments']['breakpoints']]}
        configured = True
    elif command == 'configurationDone' and '--no-config-done' in sys.argv:
        send({'type':'response','request_seq':request['seq'],'success':False,'message':'configurationDone unsupported'})
        continue
    elif command == 'stackTrace':
        body = {'stackFrames':[{'id':7,'name':'main','line':2}]}
    elif command == 'scopes':
        body = {'scopes':[{'name':'Locals','variablesReference':8}]}
    elif command == 'variables':
        body = {'variables':[{'name':'answer','value':'42','variablesReference':0}]}
    send({'type':'response','request_seq':request['seq'],'success':True,'command':command,'body':body})
    if command in ('launch', 'attach'):
        send({'type':'event','event':'initialized'})
    if command in ('configurationDone','next','stepIn','stepOut') or (command == 'setExceptionBreakpoints' and '--no-config-done' in sys.argv):
        send({'type':'event','event':'stopped','body':{'threadId':1}})
    if command == 'continue':
        send({'type':'event','event':'continued'})
    if command == 'disconnect':
        send({'type':'event','event':'terminated'})
        break
