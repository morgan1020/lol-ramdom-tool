import https from 'node:https'
import {fork} from 'node:child_process'
import {readFileSync,writeFileSync} from 'node:fs'
import {setTimeout as wait} from 'node:timers/promises'
import {WebSocket,WebSocketServer} from 'ws'
import {createLobbyProbe,requestClient,discoverConnection} from '../release/v2/base/src/desktop/lcu.js'
import {registerLobbyIpc as original} from '../release/v2/base/src/desktop/lobbyIpc.js'
import {createLobbySource,registerLobbyIpc} from '../src/desktop/lobbyIpc.js'
const [mode,run] = process.argv.slice(2)
if (!/^(mock|live|poll|push)$/.test(mode) || !/^(live|[0-9]+)$/.test(run)) throw Error('請指定 mock 與測試編號')
const lobbyPath='/lol-lobby/v2/lobby', phase='/lol-gameflow/v1/gameflow-phase'
const topics=['OnJsonApiEvent_lol-lobby_v2_lobby','OnJsonApiEvent_lol-gameflow_v1_gameflow-phase']
const clock=()=>performance.timeOrigin+performance.now()
if(mode==='mock'||mode==='live'){
  const live=mode==='live'
  let changed={}, clients=[], rev=0
  function lobby(){
    const members=[1,2,3,4,5+rev].map(summonerId=>({summonerId,puuid:'fake-'+summonerId,isLeader:summonerId===1,firstPositionPreference:'TOP',secondPositionPreference:'MIDDLE'}))
    return {members,localMember:members[0],gameConfig:{queueId:420,mapId:11}}
  }
  let port='live'
  if(!live){
    const server=https.createServer({key:readFileSync('release/lcu-bench/key.pem'),cert:readFileSync('release/lcu-bench/cert.pem')},(req,res)=>{
      const id=Number(req.url.split('/').pop())
      res.end(JSON.stringify(req.url===phase?'Lobby':req.url===lobbyPath?lobby():{gameName:'Mock'+id,tagLine:'TEST',puuid:'fake-'+id}))
    })
    const wss=new WebSocketServer({server})
    wss.on('connection',s=>s.on('message',m=>{if(JSON.parse(m)[1]===topics[0])clients.push(s)}))
    await new Promise(r=>server.listen(0,'127.0.0.1',r))
    port=String(server.address().port)
  }
  let ready=0, rows=[]
  const workers=['poll','push'].map(m=>fork(new URL(import.meta.url),[m,port]))
  function send(msg){for(const w of workers)w.send(msg)}
  for(const w of workers){
    w.on('exit',code=>{if(code)process.exit(1)})
    w.on('message',async msg=>{
      if(msg==='ready'&&++ready===2){
        console.log('ready',run)
        await wait(1200)
        send('start')
        await wait(65000)
        send('idle')
        if(!live){
          await wait(500)
          for(let i=1;i<=12;i++){
            rev=i
            changed[5+i]=clock()
            for(const s of clients)s.send(JSON.stringify([8,topics[0],{uri:lobbyPath,eventType:'Update',data:lobby()}]))
            await wait(4250)
          }
          send('active')
        }
      }else if(msg.mode){
        if(msg.stage==='active')msg.lags=msg.updates.map(([id,t])=>+(t-changed[id]).toFixed(2))
        delete msg.updates
        rows.push(msg)
        console.log(msg)
        writeFileSync('release/lcu-bench/integrated'+run+'.json',JSON.stringify(rows,null,2))
        if(rows.length===(live?2:4))process.exit(0)
      }
    })
  }
}else{
  process.on('disconnect',()=>process.exit(0))
  const live=run==='live'
  const connection=live?await discoverConnection():{port:Number(run),password:'mock'}
  let requests=0,events=0,errors=0,updates=[],size=0,started,cpu,rss=[]
  const probe=createLobbyProbe({discover:async()=>connection,request:(...args)=>{requests++;return requestClient(...args)}})
  function accept(reply){
    if(!reply.ok){errors++;if(!size){console.log('initial read failed');process.exit(1)}return}
    if(!size)process.send('ready')
    size=reply.lobby.players.length
    if(!live)updates.push([Number(reply.lobby.players.at(-1).id.split('-')[1]),clock()])
  }
  const handlers={},win={isDestroyed:()=>false,webContents:{send:(_,reply)=>accept(reply)}}
  const register=mode==='poll'?original:registerLobbyIpc
  class Socket extends WebSocket {
    constructor(...args){super(...args);this.on('message',()=>events++)}
  }
  const source=mode==='poll'?{reset:probe.reset,poll:async signal=>{
    const lobby=await probe.poll(signal)
    return lobby?{ok:true,lobby}:null
  }}:createLobbySource({read:true},null,{Socket, discover:async()=>connection,request:(...args)=>{requests++;return requestClient(...args)}})
  register({ipcMain:{handle:(k,h)=>handlers[k]=h},isSender:()=>true,getWindow:()=>win,source})
  handlers['lol:set-follow']({},true)
  setInterval(()=>rss.push(process.memoryUsage.rss()/1048576),1000)
  process.on('message',stage=>{
    if(stage!=='start'){
      const elapsed=performance.now()-started, used=process.cpuUsage(cpu)
      process.send({mode,stage,elapsed,requests,events,errors,size,updates,cpuMs:(used.user+used.system)/1000,rss:rss.sort((a,b)=>a-b)[Math.floor(rss.length/2)]})
    }
    started=performance.now();cpu=process.cpuUsage();requests=events=errors=0;updates=[];rss=[]
  })
}
