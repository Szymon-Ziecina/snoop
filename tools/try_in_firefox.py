#!/usr/bin/env python3
"""Opens local pages in a hidden Firefox with an empty profile, to see where an upload ends up.
try_in_firefox.py FOLDER NAME...    opens FOLDER/NAME_p.html, prints the final address, saves FOLDER/NAME.png
"""
import shutil,socket,json,subprocess,time,sys,base64,tempfile,os
from concurrent.futures import ThreadPoolExecutor
S=os.path.abspath(sys.argv[1])
def one(a):
    n,port=a; prof=tempfile.mkdtemp(prefix='spyglass-firefox-'); open(prof+'/user.js','w').write(f'user_pref("marionette.port",{port});user_pref("datareporting.policy.dataSubmissionEnabled",false);user_pref("browser.shell.checkDefaultBrowser",false);')
    env=dict(os.environ,MOZ_HEADLESS_WIDTH='1300',MOZ_HEADLESS_HEIGHT='900')
    p=subprocess.Popen(['firefox','--headless','--no-remote','--marionette','-profile',prof],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,env=env)
    try:
        for _ in range(60):
            try: s=socket.create_connection(('127.0.0.1',port),1); break
            except OSError: time.sleep(.3)
        f=s.makefile('rb')
        def rd():
            l=b''
            while (c:=f.read(1))!=b':': l+=c
            return json.loads(f.read(int(l)))
        rd(); i=[0]
        def cmd(c,**k):
            i[0]+=1; m=json.dumps([0,i[0],c,k]).encode(); s.sendall(str(len(m)).encode()+b':'+m); return rd()
        s.settimeout(30); cmd('WebDriver:NewSession')
        cmd('WebDriver:Navigate',url=f'file://{S}/{n}_p.html'); time.sleep(9)
        u=cmd('WebDriver:GetCurrentURL')[3]; t=cmd('WebDriver:GetTitle')[3]
        open(f'{S}/{n}.png','wb').write(base64.b64decode(cmd('WebDriver:TakeScreenshot',full=False)[3]['value']))
        return f"{n}: {t['value']} | {u['value'][:140]}"
    except Exception as e: return f'{n}: {e!r}'
    finally: p.terminate(); p.wait(); shutil.rmtree(prof,ignore_errors=True)
with ThreadPoolExecutor(5) as e:
    for r in e.map(one,zip(sys.argv[2:],range(2830,2840))): print(r)
